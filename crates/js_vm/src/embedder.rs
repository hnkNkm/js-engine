use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use js_common::AtomId;

use crate::arena::{AsyncFrameId, ObjectId, RealmId};
use crate::gc::TraceSink;
use crate::shape::PropKey;
use crate::value::JsValue;
use crate::vm::Runtime;

#[derive(Clone, Debug, PartialEq)]
pub enum VmError {
    Throw(JsValue),
    RuntimeError(String),
    ReferenceError(String),
    TypeError(String),
    SyntaxError(String),
    RangeError(String),
    UriError(String),
    EvalError(String),
    Interrupted,
    OutOfMemory,
}

impl std::fmt::Display for VmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Throw(v) => write!(f, "Uncaught {v:?}"),
            Self::RuntimeError(m) => write!(f, "Error: {m}"),
            Self::ReferenceError(m) => write!(f, "ReferenceError: {m}"),
            Self::TypeError(m) => write!(f, "TypeError: {m}"),
            Self::SyntaxError(m) => write!(f, "SyntaxError: {m}"),
            Self::RangeError(m) => write!(f, "RangeError: {m}"),
            Self::UriError(m) => write!(f, "URIError: {m}"),
            Self::EvalError(m) => write!(f, "EvalError: {m}"),
            Self::Interrupted => write!(f, "Error: execution interrupted"),
            Self::OutOfMemory => write!(f, "RangeError: out of heap memory"),
        }
    }
}

impl std::error::Error for VmError {}

#[derive(Clone, Debug, Default)]
pub struct InterruptHandle(Arc<AtomicBool>);

impl InterruptHandle {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn interrupt(&self) {
        self.0.store(true, Ordering::Release);
    }

    #[inline]
    pub fn clear(&self) {
        self.0.store(false, Ordering::Release);
    }

    #[inline]
    pub fn is_interrupted(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

pub trait HostHooks {
    fn console_log(&mut self, line: &str);
    fn now_millis(&self) -> f64;
    fn load_module(
        &mut self,
        _referrer: &str,
        specifier: &str,
    ) -> Result<(String, String), String> {
        Err(format!("module loader not configured for {specifier:?}"))
    }
    fn resolve_module(&mut self, _referrer: &str, _specifier: &str) -> Option<String> {
        None
    }

    /// UTF-16-aware module loader hook. The default implementation converts
    /// `referrer` and `specifier` lossily and delegates to [`Self::load_module`],
    /// preserving compatibility with existing hosts. Hosts that need exact lone
    /// surrogates in module specifiers can override this method.
    fn load_module_utf16(
        &mut self,
        referrer: &[u16],
        specifier: &[u16],
    ) -> Result<(String, String), String> {
        let referrer = String::from_utf16_lossy(referrer);
        let specifier = String::from_utf16_lossy(specifier);
        self.load_module(&referrer, &specifier)
    }

    /// UTF-16-aware module resolver hook. The default implementation converts
    /// `referrer` and `specifier` lossily and delegates to
    /// [`Self::resolve_module`].
    fn resolve_module_utf16(&mut self, referrer: &[u16], specifier: &[u16]) -> Option<String> {
        let referrer = String::from_utf16_lossy(referrer);
        let specifier = String::from_utf16_lossy(specifier);
        self.resolve_module(&referrer, &specifier)
    }
    fn check_interrupt(&mut self) -> bool {
        false
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        None
    }

    /// Called when a promise in `realm` becomes unhandled (`handled == false`)
    /// or when a previously unhandled rejection becomes handled
    /// (`handled == true`). This runs alongside the optional JS rejection
    /// tracker configured with `Runtime::set_promise_rejection_tracker`.
    fn on_unhandled_rejection(
        &mut self,
        _realm: RealmId,
        _promise: JsValue,
        _reason: JsValue,
        _handled: bool,
    ) {
    }

    /// Schedules a host task (macrotask) for `callback` in `realm` and returns
    /// a host-defined task id. The engine does not run an event loop; the host
    /// invokes the callback later (for example with `Runtime::call_value`) and
    /// may use `cancel_task` to cancel it. The default returns a `TypeError`
    /// because no task scheduler is configured.
    fn schedule_task(&mut self, _realm: RealmId, _callback: JsValue) -> Result<u64, VmError> {
        Err(VmError::TypeError(
            "host task scheduler not configured".into(),
        ))
    }

    /// Cancels a task previously scheduled with `schedule_task`. Returns
    /// `true` when the host removed the task.
    fn cancel_task(&mut self, _realm: RealmId, _id: u64) -> bool {
        false
    }
}

pub struct StdoutHostHooks;

impl HostHooks for StdoutHostHooks {
    fn console_log(&mut self, line: &str) {
        println!("{line}");
    }

    fn now_millis(&self) -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64() * 1000.0)
            .unwrap_or(0.0)
    }
}

#[derive(Default)]
pub struct BufferHostHooks {
    pub logs: Vec<String>,
}

impl HostHooks for BufferHostHooks {
    fn console_log(&mut self, line: &str) {
        self.logs.push(line.to_string());
    }

    fn now_millis(&self) -> f64 {
        0.0
    }
}

/// A property descriptor returned by `HostObject::get_own_property_descriptor`
/// or passed to `HostObject::define_own_property`.
///
/// `None` means the corresponding descriptor field is absent. Data descriptors
/// use `value`/`writable`; accessor descriptors use `get`/`set`.
/// `HostPropertyDescriptor::data` and `HostPropertyDescriptor::accessor` create
/// descriptors with `enumerable` and `configurable` defaulting to `true`, which
/// matches typical DOM-like host properties; use the builder methods to
/// override individual attributes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HostPropertyDescriptor {
    pub value: Option<JsValue>,
    pub writable: Option<bool>,
    pub get: Option<JsValue>,
    pub set: Option<JsValue>,
    pub enumerable: Option<bool>,
    pub configurable: Option<bool>,
}

impl HostPropertyDescriptor {
    /// Creates a writable, enumerable, configurable data descriptor.
    pub fn data(value: JsValue) -> Self {
        Self {
            value: Some(value),
            writable: Some(true),
            enumerable: Some(true),
            configurable: Some(true),
            ..Self::default()
        }
    }

    /// Creates an enumerable, configurable accessor descriptor. Pass
    /// `JsValue::UNDEFINED` for a missing getter or setter.
    pub fn accessor(get: JsValue, set: JsValue) -> Self {
        Self {
            get: Some(get),
            set: Some(set),
            enumerable: Some(true),
            configurable: Some(true),
            ..Self::default()
        }
    }

    pub fn writable(mut self, writable: bool) -> Self {
        self.writable = Some(writable);
        self
    }

    pub fn enumerable(mut self, enumerable: bool) -> Self {
        self.enumerable = Some(enumerable);
        self
    }

    pub fn configurable(mut self, configurable: bool) -> Self {
        self.configurable = Some(configurable);
        self
    }

    pub fn with_get(mut self, get: JsValue) -> Self {
        self.get = Some(get);
        self
    }

    pub fn with_set(mut self, set: JsValue) -> Self {
        self.set = Some(set);
        self
    }

    pub fn is_accessor(&self) -> bool {
        self.get.is_some() || self.set.is_some()
    }

    pub fn is_data(&self) -> bool {
        self.value.is_some() || self.writable.is_some()
    }
}

/// Host object interface. All methods except `type_name` and `trace` have
/// backward-compatible defaults. Host objects can expose string and symbol
/// properties, descriptors, own-key enumeration, extensibility, and callable
/// or constructable behavior.
pub trait HostObject: Any {
    fn type_name(&self) -> &str;

    /// Internal `[[Prototype]]` object of this host object. Callable host
    /// objects that return `None` inherit the realm's `Function.prototype`.
    fn prototype(&self, _rt: &Runtime, _realm: RealmId) -> Option<ObjectId> {
        None
    }

    /// Legacy string-property read hook. `get_prop_key` calls this for atom
    /// keys by default.
    fn get_prop(
        &self,
        _rt: &mut Runtime,
        _realm: RealmId,
        _key: AtomId,
    ) -> Result<Option<JsValue>, VmError> {
        Ok(None)
    }

    /// Legacy string-property write hook. `set_prop_key` calls this for atom
    /// keys by default.
    fn set_prop(
        &mut self,
        _rt: &mut Runtime,
        _realm: RealmId,
        _key: AtomId,
        _value: JsValue,
    ) -> Result<bool, VmError> {
        Ok(false)
    }

    /// Key-aware property read. The default forwards atom keys to `get_prop`
    /// and returns `None` for symbol keys.
    fn get_prop_key(
        &self,
        rt: &mut Runtime,
        realm: RealmId,
        key: PropKey,
    ) -> Result<Option<JsValue>, VmError> {
        match key {
            PropKey::Atom(atom) => self.get_prop(rt, realm, atom),
            PropKey::Symbol(_) => Ok(None),
        }
    }

    /// Key-aware property write. The default forwards atom keys to `set_prop`
    /// and returns `false` for symbol keys.
    fn set_prop_key(
        &mut self,
        rt: &mut Runtime,
        realm: RealmId,
        key: PropKey,
        value: JsValue,
    ) -> Result<bool, VmError> {
        match key {
            PropKey::Atom(atom) => self.set_prop(rt, realm, atom, value),
            PropKey::Symbol(_) => Ok(false),
        }
    }

    /// Own property keys (including symbol keys and numeric string atoms).
    /// Keys beginning with `'\0'` (private class names) are filtered by the
    /// engine. Order is the host's enumeration order. The default returns no
    /// keys, preserving the legacy behavior where host properties were only
    /// reachable through property access.
    fn own_keys(&self, _rt: &mut Runtime, _realm: RealmId) -> Result<Vec<PropKey>, VmError> {
        Ok(Vec::new())
    }

    /// Returns the own property descriptor for `key`. The default derives a
    /// writable/enumerable/configurable data descriptor from `get_prop_key`
    /// when it returns `Some`.
    fn get_own_property_descriptor(
        &self,
        rt: &mut Runtime,
        realm: RealmId,
        key: PropKey,
    ) -> Result<Option<HostPropertyDescriptor>, VmError> {
        Ok(self
            .get_prop_key(rt, realm, key)?
            .map(HostPropertyDescriptor::data))
    }

    /// Defines or updates an own property from a (possibly partial) descriptor.
    /// The default delegates simple data descriptors carrying a value to
    /// `set_prop_key`; richer behavior (flags, accessors, new properties) must
    /// be implemented by the host.
    fn define_own_property(
        &mut self,
        rt: &mut Runtime,
        realm: RealmId,
        key: PropKey,
        desc: &HostPropertyDescriptor,
    ) -> Result<bool, VmError> {
        if desc.is_accessor() {
            return Ok(false);
        }
        match desc.value {
            Some(value) => self.set_prop_key(rt, realm, key, value),
            None => Ok(false),
        }
    }

    /// Deletes an own property. The default reports failure (`false`).
    fn delete_own_property(
        &mut self,
        _rt: &mut Runtime,
        _realm: RealmId,
        _key: PropKey,
    ) -> Result<bool, VmError> {
        Ok(false)
    }

    /// Reports whether `key` is present on this host object (own property).
    /// The default checks `get_own_property_descriptor`; the VM falls back to
    /// the host's prototype chain when this returns `false`.
    fn has_property(
        &self,
        rt: &mut Runtime,
        realm: RealmId,
        key: PropKey,
    ) -> Result<bool, VmError> {
        Ok(self.get_own_property_descriptor(rt, realm, key)?.is_some())
    }

    fn is_extensible(&self) -> bool {
        true
    }

    /// Attempts to make the host object non-extensible. Returns `true` when
    /// extensibility was disabled. The default returns `false`.
    fn prevent_extensions(&mut self) -> bool {
        false
    }

    /// Freezes own properties and prevents extensions. The default walks
    /// `own_keys` and `get_own_property_descriptor`, applying non-writable /
    /// non-configurable updates through `define_own_property` before calling
    /// `prevent_extensions`. Hosts may override for more efficient behavior.
    fn freeze(&mut self, rt: &mut Runtime, realm: RealmId) -> Result<bool, VmError> {
        let keys = self.own_keys(rt, realm)?;
        for key in keys {
            let Some(current) = self.get_own_property_descriptor(rt, realm, key)? else {
                continue;
            };
            let already_frozen = current.configurable == Some(false)
                && (current.is_accessor() || current.writable == Some(false));
            if already_frozen {
                continue;
            }
            let update = HostPropertyDescriptor {
                configurable: Some(false),
                writable: if current.is_accessor() {
                    None
                } else {
                    Some(false)
                },
                ..Default::default()
            };
            if !self.define_own_property(rt, realm, key, &update)? {
                return Ok(false);
            }
        }
        Ok(self.prevent_extensions())
    }

    /// Seals own properties and prevents extensions. The default walks
    /// `own_keys` and `get_own_property_descriptor`, applying non-configurable
    /// updates through `define_own_property` before calling
    /// `prevent_extensions`.
    fn seal(&mut self, rt: &mut Runtime, realm: RealmId) -> Result<bool, VmError> {
        let keys = self.own_keys(rt, realm)?;
        for key in keys {
            let Some(current) = self.get_own_property_descriptor(rt, realm, key)? else {
                continue;
            };
            if current.configurable == Some(false) {
                continue;
            }
            let update = HostPropertyDescriptor {
                configurable: Some(false),
                ..Default::default()
            };
            if !self.define_own_property(rt, realm, key, &update)? {
                return Ok(false);
            }
        }
        Ok(self.prevent_extensions())
    }

    /// Reports whether the host object is frozen. The default checks
    /// extensibility and each own property descriptor.
    fn is_frozen(&self, rt: &mut Runtime, realm: RealmId) -> Result<bool, VmError> {
        if self.is_extensible() {
            return Ok(false);
        }
        let keys = self.own_keys(rt, realm)?;
        for key in keys {
            let Some(desc) = self.get_own_property_descriptor(rt, realm, key)? else {
                continue;
            };
            if desc.configurable != Some(false) {
                return Ok(false);
            }
            if !desc.is_accessor() && desc.writable != Some(false) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Reports whether the host object is sealed. The default checks
    /// extensibility and each own property descriptor.
    fn is_sealed(&self, rt: &mut Runtime, realm: RealmId) -> Result<bool, VmError> {
        if self.is_extensible() {
            return Ok(false);
        }
        let keys = self.own_keys(rt, realm)?;
        for key in keys {
            let Some(desc) = self.get_own_property_descriptor(rt, realm, key)? else {
                continue;
            };
            if desc.configurable != Some(false) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn is_callable(&self) -> bool {
        false
    }

    /// Calls a callable host object. The default raises a `TypeError`.
    fn call(
        &mut self,
        _rt: &mut Runtime,
        _realm: RealmId,
        _this: JsValue,
        _args: &[JsValue],
    ) -> Result<JsValue, VmError> {
        Err(VmError::TypeError(format!(
            "{} is not callable",
            self.type_name()
        )))
    }

    fn is_constructor(&self) -> bool {
        false
    }

    /// Constructs via a constructable host object. The default raises a
    /// `TypeError`.
    fn construct(
        &mut self,
        _rt: &mut Runtime,
        _realm: RealmId,
        _args: &[JsValue],
        _new_target: JsValue,
    ) -> Result<JsValue, VmError> {
        Err(VmError::TypeError(format!(
            "{} is not a constructor",
            self.type_name()
        )))
    }

    /// Marks every JS value/object/symbol stored in this host object. The
    /// embedder is responsible for tracing host-held references.
    fn trace(&self, tracer: &mut dyn TraceSink);
}

type HostCallbackFn =
    dyn FnMut(&mut Runtime, RealmId, JsValue, &[JsValue]) -> Result<JsValue, VmError>;
type HostConstructorFn =
    dyn FnMut(&mut Runtime, RealmId, &[JsValue], JsValue) -> Result<JsValue, VmError>;
type HostTraceFn = dyn Fn(&mut dyn TraceSink);

/// Convenience callable `HostObject` implementation for embedders that want
/// stateful host functions without writing a bespoke trait impl.
///
/// The callback and optional trace hook capture their own state (typically
/// shared through `Rc<RefCell<...>>`); the trace hook must mark any `JsValue`
/// stored in that state. The callback can be marked constructable with
/// `with_constructor`; `with_constructor_prototype` exposes a `prototype`
/// own property for `instanceof`/construction. Callable host functions inherit
/// the realm's `Function.prototype` when no internal prototype is given.
pub struct HostFunction {
    name: String,
    callback: Box<HostCallbackFn>,
    constructor: Option<Box<HostConstructorFn>>,
    trace: Option<Box<HostTraceFn>>,
    object_proto: Option<ObjectId>,
    constructor_prototype: Option<ObjectId>,
    prototype_writable: bool,
    extensible: bool,
}

impl HostFunction {
    pub fn new(
        name: impl Into<String>,
        callback: impl FnMut(&mut Runtime, RealmId, JsValue, &[JsValue]) -> Result<JsValue, VmError>
            + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            callback: Box::new(callback),
            constructor: None,
            trace: None,
            object_proto: None,
            constructor_prototype: None,
            prototype_writable: true,
            extensible: true,
        }
    }

    pub fn with_trace(mut self, trace: impl Fn(&mut dyn TraceSink) + 'static) -> Self {
        self.trace = Some(Box::new(trace));
        self
    }

    pub fn with_constructor(
        mut self,
        constructor: impl FnMut(&mut Runtime, RealmId, &[JsValue], JsValue) -> Result<JsValue, VmError>
            + 'static,
    ) -> Self {
        self.constructor = Some(Box::new(constructor));
        self
    }

    pub fn with_prototype(mut self, prototype: ObjectId) -> Self {
        self.object_proto = Some(prototype);
        self
    }

    pub fn with_constructor_prototype(mut self, prototype: ObjectId) -> Self {
        self.constructor_prototype = Some(prototype);
        self
    }
}

impl HostObject for HostFunction {
    fn type_name(&self) -> &str {
        &self.name
    }

    fn prototype(&self, _rt: &Runtime, _realm: RealmId) -> Option<ObjectId> {
        self.object_proto
    }

    fn get_prop_key(
        &self,
        _rt: &mut Runtime,
        _realm: RealmId,
        key: PropKey,
    ) -> Result<Option<JsValue>, VmError> {
        if key == PropKey::Atom(AtomId::PROTOTYPE) {
            if let Some(proto) = self.constructor_prototype {
                return Ok(Some(JsValue::from_object(proto)));
            }
        }
        Ok(None)
    }

    fn own_keys(&self, _rt: &mut Runtime, _realm: RealmId) -> Result<Vec<PropKey>, VmError> {
        if self.constructor_prototype.is_some() {
            Ok(vec![PropKey::Atom(AtomId::PROTOTYPE)])
        } else {
            Ok(Vec::new())
        }
    }

    fn get_own_property_descriptor(
        &self,
        rt: &mut Runtime,
        realm: RealmId,
        key: PropKey,
    ) -> Result<Option<HostPropertyDescriptor>, VmError> {
        if key == PropKey::Atom(AtomId::PROTOTYPE) {
            if let Some(proto) = self.constructor_prototype {
                return Ok(Some(
                    HostPropertyDescriptor::data(JsValue::from_object(proto))
                        .writable(self.prototype_writable)
                        .enumerable(false)
                        .configurable(false),
                ));
            }
        }
        Ok(self
            .get_prop_key(rt, realm, key)?
            .map(HostPropertyDescriptor::data))
    }

    fn set_prop_key(
        &mut self,
        _rt: &mut Runtime,
        _realm: RealmId,
        key: PropKey,
        value: JsValue,
    ) -> Result<bool, VmError> {
        if key == PropKey::Atom(AtomId::PROTOTYPE) && self.constructor_prototype.is_some() {
            if !self.prototype_writable {
                return Ok(false);
            }
            if let Some(obj) = value.as_object() {
                self.constructor_prototype = Some(obj);
                return Ok(true);
            }
            return Ok(false);
        }
        Ok(false)
    }

    fn define_own_property(
        &mut self,
        _rt: &mut Runtime,
        _realm: RealmId,
        key: PropKey,
        desc: &HostPropertyDescriptor,
    ) -> Result<bool, VmError> {
        if key == PropKey::Atom(AtomId::PROTOTYPE) && self.constructor_prototype.is_some() {
            if desc.is_accessor()
                || desc.enumerable == Some(true)
                || desc.configurable == Some(true)
                || (desc.writable == Some(true) && !self.prototype_writable)
            {
                return Ok(false);
            }
            if let Some(value) = desc.value {
                if !self.prototype_writable {
                    return Ok(false);
                }
                let Some(obj) = value.as_object() else {
                    return Ok(false);
                };
                self.constructor_prototype = Some(obj);
            }
            if desc.writable == Some(false) {
                self.prototype_writable = false;
            }
            return Ok(true);
        }
        Ok(false)
    }

    fn is_extensible(&self) -> bool {
        self.extensible
    }

    fn prevent_extensions(&mut self) -> bool {
        self.extensible = false;
        true
    }

    fn is_callable(&self) -> bool {
        true
    }

    fn call(
        &mut self,
        rt: &mut Runtime,
        realm: RealmId,
        this: JsValue,
        args: &[JsValue],
    ) -> Result<JsValue, VmError> {
        (self.callback)(rt, realm, this, args)
    }

    fn is_constructor(&self) -> bool {
        self.constructor.is_some()
    }

    fn construct(
        &mut self,
        rt: &mut Runtime,
        realm: RealmId,
        args: &[JsValue],
        new_target: JsValue,
    ) -> Result<JsValue, VmError> {
        match self.constructor.as_mut() {
            Some(constructor) => constructor(rt, realm, args, new_target),
            None => Err(VmError::TypeError(format!(
                "{} is not a constructor",
                self.name
            ))),
        }
    }

    fn trace(&self, tracer: &mut dyn TraceSink) {
        if let Some(proto) = self.object_proto {
            tracer.mark_object(proto);
        }
        if let Some(proto) = self.constructor_prototype {
            tracer.mark_object(proto);
        }
        if let Some(trace) = &self.trace {
            trace(tracer);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct GlobalLexicalBinding {
    pub value: JsValue,
    pub is_const: bool,
}

/// A module export table entry. Local exports point directly at the binding
/// cell; re-exports are symbolic (`specifier` is resolved through the module's
/// `imports_by_spec` table) and become live cells at module finalization.
#[derive(Clone, Debug)]
pub enum ModuleExportEntry {
    Local { cell: ObjectId },
    Specifier { specifier: AtomId, name: AtomId },
    Ambiguous,
}

/// Per-module state stored in `RealmData::module_records` and rooted by GC.
#[derive(Clone, Debug)]
pub struct ModuleRecord {
    pub namespace: ObjectId,
    pub canonical_id: String,
    pub import_meta: ObjectId,
    pub exports: HashMap<AtomId, ModuleExportEntry>,
    pub star_specifiers: Vec<AtomId>,
    pub imports_by_spec: HashMap<AtomId, ObjectId>,
    pub resolved_exports: HashMap<AtomId, ObjectId>,
    pub eval_promise: Option<ObjectId>,
    pub finalized: bool,
}

#[derive(Debug)]
pub struct RealmData {
    pub id: RealmId,
    pub object_proto: ObjectId,
    pub array_proto: ObjectId,
    pub string_proto: ObjectId,
    pub number_proto: ObjectId,
    pub boolean_proto: ObjectId,
    pub symbol_proto: ObjectId,
    pub bigint_proto: ObjectId,
    pub function_proto: ObjectId,
    pub generator_proto: ObjectId,
    pub async_iterator_proto: ObjectId,
    pub async_generator_proto: ObjectId,
    pub async_from_sync_iterator_proto: ObjectId,
    pub date_proto: ObjectId,
    pub promise_proto: ObjectId,
    pub regexp_proto: ObjectId,
    pub map_proto: ObjectId,
    pub set_proto: ObjectId,
    pub weak_map_proto: ObjectId,
    pub weak_set_proto: ObjectId,
    pub weak_ref_proto: ObjectId,
    pub finalization_registry_proto: ObjectId,
    pub array_buffer_proto: ObjectId,
    pub shared_array_buffer_proto: ObjectId,
    pub typed_array_proto: ObjectId,
    pub typed_array_protos: [ObjectId; 11],
    pub data_view_proto: ObjectId,
    pub error_proto: ObjectId,
    pub type_error_proto: ObjectId,
    pub reference_error_proto: ObjectId,
    pub syntax_error_proto: ObjectId,
    pub range_error_proto: ObjectId,
    pub uri_error_proto: ObjectId,
    pub eval_error_proto: ObjectId,
    pub aggregate_error_proto: ObjectId,
    pub global_object: ObjectId,
    /// Script top-level `let`/`const`/`class` bindings. These live in the global
    /// lexical environment and intentionally shadow (but do not become) properties
    /// of `global_object`. `value == JsValue::TDZ` means the binding is declared
    /// but not yet initialized.
    pub global_lexicals: HashMap<AtomId, GlobalLexicalBinding>,
    pub module_cache: HashMap<String, ObjectId>,
    pub module_records: HashMap<ObjectId, ModuleRecord>,
    /// Reverse map from a binding cell to the (namespace, export name) data
    /// properties that mirror its value.
    pub cell_exports: HashMap<ObjectId, Vec<(ObjectId, AtomId)>>,
    pub promise_rejection_tracker: JsValue,
    /// Intrinsic `%Promise%` constructor for this realm (used as the default
    /// constructor in `SpeciesConstructor` even if the global binding changes).
    pub promise_ctor: JsValue,
    /// Set by `Runtime::destroy_realm`. Destroyed realms are skipped by GC
    /// root scanning and their slot can be reused by `Runtime::create_realm`.
    pub destroyed: bool,
}

#[derive(Clone, Debug)]
pub enum MicrotaskJob {
    Call(JsValue),
    PromiseReaction {
        on_fulfill: JsValue,
        on_reject: JsValue,
        target: Option<ObjectId>,
        cap_resolve: JsValue,
        cap_reject: JsValue,
        settled_val: JsValue,
        is_reject: bool,
    },
    PromiseThenable {
        promise: ObjectId,
        thenable: JsValue,
        then_fn: JsValue,
    },
    ResumeAsync {
        frame_id: AsyncFrameId,
        settled_val: JsValue,
        is_reject: bool,
    },
    FinalizationRegistryCleanup {
        callback: JsValue,
        held_value: JsValue,
    },
}

/// A queued microtask tagged with the realm that owns its execution context.
#[derive(Clone, Debug)]
pub struct QueuedMicrotask {
    pub realm: RealmId,
    pub job: MicrotaskJob,
}

#[derive(Debug, Default)]
pub struct MicrotaskQueue {
    queue: VecDeque<QueuedMicrotask>,
}

impl MicrotaskQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enqueue(&mut self, realm: RealmId, job: JsValue) {
        self.enqueue_job(realm, MicrotaskJob::Call(job));
    }

    pub fn enqueue_job(&mut self, realm: RealmId, job: MicrotaskJob) {
        self.queue.push_back(QueuedMicrotask { realm, job });
    }

    pub fn pop(&mut self) -> Option<QueuedMicrotask> {
        self.queue.pop_front()
    }

    /// Removes and returns the oldest queued job for `realm`, leaving jobs
    /// belonging to other realms in FIFO order.
    pub fn pop_for_realm(&mut self, realm: RealmId) -> Option<QueuedMicrotask> {
        let idx = self.queue.iter().position(|queued| queued.realm == realm)?;
        self.queue.remove(idx)
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    pub fn has_pending_for(&self, realm: RealmId) -> bool {
        self.queue.iter().any(|queued| queued.realm == realm)
    }

    pub fn remove_realm(&mut self, realm: RealmId) {
        self.queue.retain(|queued| queued.realm != realm);
    }

    pub fn iter(&self) -> impl Iterator<Item = &MicrotaskJob> {
        self.queue.iter().map(|queued| &queued.job)
    }

    pub fn iter_queued(&self) -> impl Iterator<Item = &QueuedMicrotask> {
        self.queue.iter()
    }
}
