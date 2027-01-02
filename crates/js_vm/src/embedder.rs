use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use js_common::AtomId;

use crate::arena::{AsyncFrameId, ObjectId, RealmId};
use crate::gc::TraceSink;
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
    fn check_interrupt(&mut self) -> bool {
        false
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        None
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

pub trait HostObject: Any {
    fn type_name(&self) -> &str;

    fn prototype(&self, _rt: &Runtime, _realm: RealmId) -> Option<ObjectId> {
        None
    }

    fn get_prop(
        &self,
        _rt: &mut Runtime,
        _realm: RealmId,
        _key: AtomId,
    ) -> Result<Option<JsValue>, VmError> {
        Ok(None)
    }

    fn set_prop(
        &mut self,
        _rt: &mut Runtime,
        _realm: RealmId,
        _key: AtomId,
        _value: JsValue,
    ) -> Result<bool, VmError> {
        Ok(false)
    }

    fn trace(&self, tracer: &mut dyn TraceSink);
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
    pub date_proto: ObjectId,
    pub promise_proto: ObjectId,
    pub regexp_proto: ObjectId,
    pub map_proto: ObjectId,
    pub set_proto: ObjectId,
    pub weak_map_proto: ObjectId,
    pub weak_set_proto: ObjectId,
    pub weak_ref_proto: ObjectId,
    pub array_buffer_proto: ObjectId,
    pub typed_array_proto: ObjectId,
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
}

#[derive(Debug, Default)]
pub struct MicrotaskQueue {
    queue: VecDeque<MicrotaskJob>,
}

impl MicrotaskQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enqueue(&mut self, job: JsValue) {
        self.queue.push_back(MicrotaskJob::Call(job));
    }

    pub fn enqueue_job(&mut self, job: MicrotaskJob) {
        self.queue.push_back(job);
    }

    pub fn pop(&mut self) -> Option<MicrotaskJob> {
        self.queue.pop_front()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &MicrotaskJob> {
        self.queue.iter()
    }
}
