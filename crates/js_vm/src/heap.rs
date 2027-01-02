use std::cell::RefCell;
use std::rc::Rc;

use js_bytecode::FunctionProto;
use js_common::AtomId;

use crate::arena::{
    AccessorId, ArrayId, AsyncFrameId, BigIntId, BufferId, ExoticId, FunctionId, HostObjectId,
    NativeFnId, ObjectId, PropStorageId, RealmId, ShapeId, StringId, SymbolId, TypedArena,
    UpvalueId,
};
use crate::bigint::JsBigInt;
use crate::builtins::collections::{MapRecord, SetRecord};
use crate::builtins::promise::PromiseRecord;
use crate::builtins::typed_array::TypedArrayRecord;
use crate::embedder::{HostObject, VmError};
use crate::regexp::CompiledRegExp;
use crate::shape::{FeedbackSlot, PropKey, PropertyFlags, ShapeTree};
use crate::string::JsHeapString;
use crate::value::JsValue;
use crate::vm::Runtime;

/// Hot 12-byte object header. Cold metadata (`__proto__`, `extensible`,
/// property flags/names) lives on the shared `Shape`.
#[derive(Clone, Copy, Debug)]
pub struct ObjectRecord {
    pub shape: ShapeId,
    pub slots: PropStorageId,
    pub exotic: u32,
}

const _: () = assert!(std::mem::size_of::<ObjectRecord>() == 12);

impl ObjectRecord {
    pub const NO_EXOTIC: u32 = u32::MAX;
}

#[derive(Clone, Debug)]
pub struct PropertySlots {
    pub values: Vec<JsValue>,
}

#[derive(Clone, Copy, Debug)]
pub struct AccessorPair {
    pub getter: JsValue,
    pub setter: JsValue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeneratorStatus {
    SuspendedStart,
    SuspendedYield,
    Executing,
    Completed,
}

#[derive(Clone, Debug)]
pub struct GeneratorState {
    pub status: GeneratorStatus,
    pub proto_id: u32,
    pub func_val: JsValue,
    pub realm: RealmId,
    pub pc: usize,
    pub resume_reg: usize,
    pub regs: Vec<JsValue>,
    pub this_val: JsValue,
    pub upvalues: Vec<UpvalueId>,
    pub raw_args: Vec<JsValue>,
}

#[derive(Clone, Debug)]
pub enum ExoticData {
    Error {
        name: AtomId,
    },
    Date(f64),
    Promise(PromiseRecord),
    Generator(Box<GeneratorState>),
    RegExp(Box<CompiledRegExp>),
    Map(MapRecord),
    Set(SetRecord),
    WeakMap(Vec<(ObjectId, JsValue)>),
    WeakSet(Vec<ObjectId>),
    WeakRef(Option<ObjectId>),
    Proxy {
        target: JsValue,
        handler: JsValue,
        revoked: bool,
    },
    ArrayBuffer(BufferId),
    TypedArray(TypedArrayRecord),
    DataView {
        buffer_obj: ObjectId,
        buffer_id: BufferId,
        byte_offset: usize,
        byte_length: usize,
    },
    HtmlDda,
}

#[derive(Clone, Debug)]
pub struct SuspendedAsyncFrame {
    pub proto_id: u32,
    pub func_val: JsValue,
    pub realm: RealmId,
    pub pc: usize,
    pub resume_reg: usize,
    pub regs: Vec<JsValue>,
    pub this_val: JsValue,
    pub upvalues: Vec<UpvalueId>,
    pub promise: ObjectId,
}

#[derive(Clone, Debug)]
pub enum NativeKind {
    Plain(NativeFn),
    PromiseSettler {
        promise: ObjectId,
        is_reject: bool,
    },
    PromiseAllStep {
        results: ArrayId,
        remaining: ObjectId,
        target: ObjectId,
        index: usize,
    },
    PromiseAllSettledStep {
        results: ArrayId,
        remaining: ObjectId,
        target: ObjectId,
        index: usize,
        is_reject: bool,
    },
    PromiseAnyRejectStep {
        errors: ArrayId,
        remaining: ObjectId,
        target: ObjectId,
        index: usize,
    },
    PromiseFinally {
        callback: JsValue,
        target: ObjectId,
        is_reject: bool,
    },
    Bound {
        target: JsValue,
        bound_this: JsValue,
        bound_args: Vec<JsValue>,
    },
}

#[derive(Clone, Debug)]
pub struct SymbolEntry {
    pub description: Option<AtomId>,
    pub registry_key: Option<AtomId>,
}

#[derive(Clone, Debug)]
pub struct JsArray {
    pub elements: Vec<JsValue>,
    pub props: Option<ObjectId>,
    pub frozen: bool,
}

#[derive(Clone, Debug)]
pub struct JsFunction {
    pub proto_id: u32,
    pub upvalues: Vec<UpvalueId>,
    pub realm: RealmId,
    pub backing_object: Option<ObjectId>,
    pub prototype_prop: Option<ObjectId>,
    pub home_object: Option<ObjectId>,
    pub is_constructor: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum UpvalueState {
    Open(usize),
    Closed(JsValue),
}

#[derive(Clone, Copy, Debug)]
pub struct JsUpvalue {
    pub state: UpvalueState,
}

pub type NativeFn = fn(&mut Runtime, RealmId, JsValue, &[JsValue]) -> Result<JsValue, VmError>;

pub struct NativeFunctionEntry {
    pub name: AtomId,
    pub kind: NativeKind,
    pub backing_object: Option<ObjectId>,
    pub is_constructor: bool,
}

pub struct Heap {
    pub objects: TypedArena<ObjectRecord>,
    pub prop_slots: TypedArena<PropertySlots>,
    pub accessors: TypedArena<AccessorPair>,
    pub exotics: TypedArena<ExoticData>,
    pub async_frames: TypedArena<SuspendedAsyncFrame>,
    pub buffers: TypedArena<Vec<u8>>,
    pub arrays: TypedArena<JsArray>,
    pub functions: TypedArena<JsFunction>,
    pub upvalues: TypedArena<JsUpvalue>,
    pub strings: TypedArena<JsHeapString>,
    pub bigints: TypedArena<JsBigInt>,
    pub host_objects: TypedArena<Rc<RefCell<dyn HostObject>>>,
    pub native_fns: Vec<NativeFunctionEntry>,
    pub symbols: Vec<SymbolEntry>,
    pub shapes: ShapeTree,
    pub protos: Vec<FunctionProto>,
    pub feedback: Vec<Vec<FeedbackSlot>>,
    pub ic_hits: u64,
    pub ic_misses: u64,
    pub gc_collections: u64,
    pub allocs_since_gc: usize,
    pub gc_threshold: usize,
    pub stress_gc: bool,
    pub max_heap_objects: Option<usize>,
    pub max_heap_bytes: Option<usize>,
    pub incremental_active: bool,
    pub barrier_buffer: Vec<JsValue>,
}

impl Default for Heap {
    fn default() -> Self {
        Self::new()
    }
}

impl Heap {
    pub fn new() -> Self {
        let symbols = vec![
            SymbolEntry {
                description: Some(AtomId::ITERATOR),
                registry_key: None,
            },
            SymbolEntry {
                description: Some(AtomId::TO_STRING_TAG),
                registry_key: None,
            },
            SymbolEntry {
                description: Some(AtomId::TO_PRIMITIVE),
                registry_key: None,
            },
            SymbolEntry {
                description: Some(AtomId::HAS_INSTANCE),
                registry_key: None,
            },
            SymbolEntry {
                description: Some(AtomId::IS_CONCAT_SPREADABLE),
                registry_key: None,
            },
            SymbolEntry {
                description: Some(AtomId::ASYNC_ITERATOR),
                registry_key: None,
            },
        ];
        Self {
            objects: TypedArena::new(),
            prop_slots: TypedArena::new(),
            accessors: TypedArena::new(),
            exotics: TypedArena::new(),
            async_frames: TypedArena::new(),
            buffers: TypedArena::new(),
            arrays: TypedArena::new(),
            functions: TypedArena::new(),
            upvalues: TypedArena::new(),
            strings: TypedArena::new(),
            bigints: TypedArena::new(),
            host_objects: TypedArena::new(),
            native_fns: Vec::new(),
            symbols,
            shapes: ShapeTree::new(),
            protos: Vec::new(),
            feedback: Vec::new(),
            ic_hits: 0,
            ic_misses: 0,
            gc_collections: 0,
            allocs_since_gc: 0,
            gc_threshold: 2048,
            stress_gc: false,
            max_heap_objects: None,
            max_heap_bytes: None,
            incremental_active: false,
            barrier_buffer: Vec::new(),
        }
    }

    pub fn register_proto(&mut self, proto: FunctionProto) -> u32 {
        let ic_count = proto.ic_count as usize;
        let id = u32::try_from(self.protos.len()).expect("too many prototypes");
        self.protos.push(proto);
        self.feedback.push(vec![FeedbackSlot::EMPTY; ic_count]);
        id
    }

    pub fn alloc_object(&mut self, prototype: Option<ObjectId>) -> ObjectId {
        self.allocs_since_gc += 1;
        let shape = self.shapes.root_shape(prototype);
        let slots = PropStorageId(self.prop_slots.alloc(PropertySlots { values: Vec::new() }));
        ObjectId(self.objects.alloc(ObjectRecord {
            shape,
            slots,
            exotic: ObjectRecord::NO_EXOTIC,
        }))
    }

    pub fn alloc_object_with_exotic(
        &mut self,
        prototype: Option<ObjectId>,
        exotic: ExoticData,
    ) -> ObjectId {
        self.allocs_since_gc += 1;
        let shape = self.shapes.root_shape(prototype);
        let slots = PropStorageId(self.prop_slots.alloc(PropertySlots { values: Vec::new() }));
        let ex_id = self.exotics.alloc(exotic);
        ObjectId(self.objects.alloc(ObjectRecord {
            shape,
            slots,
            exotic: ex_id,
        }))
    }

    pub fn alloc_accessor(&mut self, getter: JsValue, setter: JsValue) -> AccessorId {
        self.allocs_since_gc += 1;
        AccessorId(self.accessors.alloc(AccessorPair { getter, setter }))
    }

    pub fn alloc_array(&mut self, elements: Vec<JsValue>) -> ArrayId {
        self.allocs_since_gc += 1;
        ArrayId(self.arrays.alloc(JsArray {
            elements,
            props: None,
            frozen: false,
        }))
    }

    pub fn ensure_array_backing_object(&mut self, arr_id: ArrayId) -> ObjectId {
        if let Some(existing) = self.arrays.get(arr_id.0).props {
            return existing;
        }
        let obj = self.alloc_object(None);
        self.arrays.get_mut(arr_id.0).props = Some(obj);
        self.write_barrier(JsValue::from_object(obj));
        obj
    }

    pub fn alloc_function(
        &mut self,
        proto_id: u32,
        upvalues: Vec<UpvalueId>,
        realm: RealmId,
    ) -> FunctionId {
        self.allocs_since_gc += 1;
        FunctionId(self.functions.alloc(JsFunction {
            proto_id,
            upvalues,
            realm,
            backing_object: None,
            prototype_prop: None,
            home_object: None,
            is_constructor: true,
        }))
    }

    pub fn alloc_upvalue(&mut self, state: UpvalueState) -> UpvalueId {
        self.allocs_since_gc += 1;
        UpvalueId(self.upvalues.alloc(JsUpvalue { state }))
    }

    pub fn alloc_string(&mut self, s: JsHeapString) -> StringId {
        self.allocs_since_gc += 1;
        StringId(self.strings.alloc(s))
    }

    pub fn alloc_bigint(&mut self, b: JsBigInt) -> BigIntId {
        self.allocs_since_gc += 1;
        BigIntId(self.bigints.alloc(b))
    }

    pub fn alloc_host_object(&mut self, obj: Rc<RefCell<dyn HostObject>>) -> HostObjectId {
        self.allocs_since_gc += 1;
        HostObjectId(self.host_objects.alloc(obj))
    }

    pub fn alloc_symbol(
        &mut self,
        description: Option<AtomId>,
        registry_key: Option<AtomId>,
    ) -> SymbolId {
        let id = SymbolId(u32::try_from(self.symbols.len()).expect("Symbol overflow"));
        self.symbols.push(SymbolEntry {
            description,
            registry_key,
        });
        id
    }

    pub fn register_native_fn(&mut self, name: AtomId, func: NativeFn) -> NativeFnId {
        let id = NativeFnId(u32::try_from(self.native_fns.len()).expect("native fn overflow"));
        self.native_fns.push(NativeFunctionEntry {
            name,
            kind: NativeKind::Plain(func),
            backing_object: None,
            is_constructor: false,
        });
        id
    }

    pub fn register_native_ctor(&mut self, name: AtomId, func: NativeFn) -> NativeFnId {
        let id = NativeFnId(u32::try_from(self.native_fns.len()).expect("native fn overflow"));
        self.native_fns.push(NativeFunctionEntry {
            name,
            kind: NativeKind::Plain(func),
            backing_object: None,
            is_constructor: true,
        });
        id
    }

    pub fn register_native_kind(&mut self, name: AtomId, kind: NativeKind) -> NativeFnId {
        let id = NativeFnId(u32::try_from(self.native_fns.len()).expect("native fn overflow"));
        self.native_fns.push(NativeFunctionEntry {
            name,
            kind,
            backing_object: None,
            is_constructor: false,
        });
        id
    }

    pub fn alloc_async_frame(&mut self, frame: SuspendedAsyncFrame) -> AsyncFrameId {
        self.allocs_since_gc += 1;
        AsyncFrameId(self.async_frames.alloc(frame))
    }

    pub fn alloc_buffer(&mut self, bytes: Vec<u8>) -> BufferId {
        self.allocs_since_gc += 1;
        BufferId(self.buffers.alloc(bytes))
    }

    /// Tri-color write barrier recorded while incremental marking is active.
    #[inline]
    pub fn write_barrier(&mut self, val: JsValue) {
        if self.incremental_active
            && (val.is_object()
                || val.is_array()
                || val.is_js_function()
                || val.is_heap_str()
                || val.is_host_object()
                || val.is_accessor()
                || val.is_bigint())
        {
            self.barrier_buffer.push(val);
        }
    }

    pub fn ensure_fn_backing_object(
        &mut self,
        fn_id: FunctionId,
        object_proto: ObjectId,
    ) -> ObjectId {
        if let Some(existing) = self.functions.get(fn_id.0).backing_object {
            return existing;
        }
        let obj = self.alloc_object(Some(object_proto));
        self.functions.get_mut(fn_id.0).backing_object = Some(obj);
        self.write_barrier(JsValue::from_object(obj));
        obj
    }

    pub fn ensure_fn_prototype(&mut self, fn_id: FunctionId, object_proto: ObjectId) -> ObjectId {
        if let Some(existing) = self.functions.get(fn_id.0).prototype_prop {
            return existing;
        }
        let proto_obj = self.alloc_object(Some(object_proto));
        self.set_own_property_with_flags(
            proto_obj,
            AtomId::CONSTRUCTOR.into(),
            JsValue::from_function(fn_id),
            PropertyFlags::BUILTIN_METHOD,
        );
        self.functions.get_mut(fn_id.0).prototype_prop = Some(proto_obj);
        self.write_barrier(JsValue::from_object(proto_obj));
        proto_obj
    }

    pub fn ensure_native_backing_object(
        &mut self,
        nf_id: NativeFnId,
        object_proto: ObjectId,
    ) -> ObjectId {
        if let Some(existing) = self.native_fns[nf_id.0 as usize].backing_object {
            return existing;
        }
        let obj = self.alloc_object(Some(object_proto));
        self.native_fns[nf_id.0 as usize].backing_object = Some(obj);
        obj
    }

    pub fn set_object_prototype(&mut self, obj_id: ObjectId, prototype: Option<ObjectId>) {
        let cur_shape = self.objects.get(obj_id.0).shape;
        if self.shapes.get(cur_shape).prototype == prototype {
            return;
        }
        if let Some(proto) = prototype {
            self.write_barrier(JsValue::from_object(proto));
        }
        let next_shape = self.shapes.with_prototype(cur_shape, prototype);
        self.objects.get_mut(obj_id.0).shape = next_shape;
    }

    pub fn set_own_property(&mut self, obj_id: ObjectId, key: AtomId, value: JsValue) {
        let _ = self.set_own_property_key(obj_id, key.into(), value);
    }

    pub fn set_own_property_key(&mut self, obj_id: ObjectId, key: PropKey, value: JsValue) -> bool {
        self.write_barrier(value);
        let rec = *self.objects.get(obj_id.0);
        if let Some(entry) = self.shapes.lookup_entry(rec.shape, key) {
            if entry.flags.is_accessor() {
                return false;
            }
            if !entry.flags.is_writable() {
                return false;
            }
            let slots = self.prop_slots.get_mut(rec.slots.0);
            slots.values[entry.offset as usize] = value;
            return true;
        }
        if !self.shapes.get(rec.shape).extensible {
            return false;
        }
        let (next_shape, offset) = self.shapes.transition(rec.shape, key);
        let slots = self.prop_slots.get_mut(rec.slots.0);
        if offset as usize == slots.values.len() {
            slots.values.push(value);
        } else {
            if slots.values.len() <= offset as usize {
                slots.values.resize(offset as usize + 1, JsValue::UNDEFINED);
            }
            slots.values[offset as usize] = value;
        }
        self.objects.get_mut(obj_id.0).shape = next_shape;
        true
    }

    pub fn set_own_property_with_flags(
        &mut self,
        obj_id: ObjectId,
        key: PropKey,
        value: JsValue,
        flags: PropertyFlags,
    ) {
        self.write_barrier(value);
        let rec = *self.objects.get(obj_id.0);
        let (next_shape, offset) = self.shapes.transition_with_flags(rec.shape, key, flags);
        let slots = self.prop_slots.get_mut(rec.slots.0);
        if offset as usize == slots.values.len() {
            slots.values.push(value);
        } else {
            if slots.values.len() <= offset as usize {
                slots.values.resize(offset as usize + 1, JsValue::UNDEFINED);
            }
            slots.values[offset as usize] = value;
        }
        self.objects.get_mut(obj_id.0).shape = next_shape;
    }

    pub fn define_accessor(
        &mut self,
        obj_id: ObjectId,
        key: PropKey,
        getter: Option<JsValue>,
        setter: Option<JsValue>,
    ) {
        self.define_accessor_with_flags(
            obj_id,
            key,
            getter,
            setter,
            PropertyFlags::DEFAULT_ACCESSOR,
        );
    }

    pub fn define_accessor_with_flags(
        &mut self,
        obj_id: ObjectId,
        key: PropKey,
        getter: Option<JsValue>,
        setter: Option<JsValue>,
        flags: PropertyFlags,
    ) {
        let rec = *self.objects.get(obj_id.0);
        if let Some(entry) = self.shapes.lookup_entry(rec.shape, key) {
            if entry.flags.is_accessor() {
                if let Some(acc_id) =
                    self.prop_slots.get(rec.slots.0).values[entry.offset as usize].as_accessor()
                {
                    if let Some(g) = getter {
                        self.write_barrier(g);
                    }
                    if let Some(s) = setter {
                        self.write_barrier(s);
                    }
                    let pair = self.accessors.get_mut(acc_id.0);
                    if let Some(g) = getter {
                        pair.getter = g;
                    }
                    if let Some(s) = setter {
                        pair.setter = s;
                    }
                    return;
                }
            }
        }
        let acc_id = self.alloc_accessor(
            getter.unwrap_or(JsValue::UNDEFINED),
            setter.unwrap_or(JsValue::UNDEFINED),
        );
        self.set_own_property_with_flags(
            obj_id,
            key,
            JsValue::from_accessor(acc_id),
            PropertyFlags(flags.0 | PropertyFlags::ACCESSOR),
        );
    }

    pub fn delete_own_property(&mut self, obj_id: ObjectId, key: PropKey) -> bool {
        let rec = *self.objects.get(obj_id.0);
        let Some(entry) = self.shapes.lookup_entry(rec.shape, key) else {
            return true;
        };
        if !entry.flags.is_configurable() {
            return false;
        }
        let next_shape = self.shapes.remove_key(rec.shape, key);
        self.objects.get_mut(obj_id.0).shape = next_shape;
        true
    }

    pub fn has_own_property(&self, obj_id: ObjectId, key: PropKey) -> bool {
        let rec = self.objects.get(obj_id.0);
        self.shapes.lookup_entry(rec.shape, key).is_some()
    }

    pub fn lookup_own_property_entry(
        &self,
        obj_id: ObjectId,
        key: PropKey,
    ) -> Option<(JsValue, PropertyFlags)> {
        let rec = self.objects.get(obj_id.0);
        let entry = self.shapes.lookup_entry(rec.shape, key)?;
        let val = self.prop_slots.get(rec.slots.0).values[entry.offset as usize];
        Some((val, entry.flags))
    }

    pub fn has_property(&self, obj_id: ObjectId, key: PropKey) -> bool {
        let mut cur = Some(obj_id);
        let mut hops = 0usize;
        while let Some(id) = cur {
            if hops > 1024 {
                break;
            }
            let rec = self.objects.get(id.0);
            if self.shapes.lookup_entry(rec.shape, key).is_some() {
                return true;
            }
            cur = self.shapes.get(rec.shape).prototype;
            hops += 1;
        }
        false
    }

    pub fn get_property(&self, obj_id: ObjectId, key: AtomId) -> JsValue {
        self.get_property_key(obj_id, key.into())
    }

    pub fn get_property_key(&self, obj_id: ObjectId, key: PropKey) -> JsValue {
        let mut cur = Some(obj_id);
        let mut hops = 0usize;
        while let Some(id) = cur {
            if hops > 1024 {
                break;
            }
            let rec = self.objects.get(id.0);
            if let Some(entry) = self.shapes.lookup_entry(rec.shape, key) {
                let slots = self.prop_slots.get(rec.slots.0);
                return slots.values[entry.offset as usize];
            }
            cur = self.shapes.get(rec.shape).prototype;
            hops += 1;
        }
        JsValue::UNDEFINED
    }

    pub fn lookup_property_entry(
        &self,
        obj_id: ObjectId,
        key: PropKey,
    ) -> Option<(JsValue, PropertyFlags)> {
        let mut cur = Some(obj_id);
        let mut hops = 0usize;
        while let Some(id) = cur {
            if hops > 1024 {
                break;
            }
            let rec = self.objects.get(id.0);
            if let Some(entry) = self.shapes.lookup_entry(rec.shape, key) {
                let val = self.prop_slots.get(rec.slots.0).values[entry.offset as usize];
                return Some((val, entry.flags));
            }
            cur = self.shapes.get(rec.shape).prototype;
            hops += 1;
        }
        None
    }

    pub fn freeze_object(&mut self, obj_id: ObjectId) {
        let shape = self.objects.get(obj_id.0).shape;
        let frozen = self.shapes.freeze_shape(shape);
        self.objects.get_mut(obj_id.0).shape = frozen;
    }

    pub fn is_frozen(&self, obj_id: ObjectId) -> bool {
        let shape = self.objects.get(obj_id.0).shape;
        self.shapes.is_frozen(shape)
    }

    pub fn prevent_extensions(&mut self, obj_id: ObjectId) {
        let shape = self.objects.get(obj_id.0).shape;
        let next = self.shapes.prevent_extensions_shape(shape);
        self.objects.get_mut(obj_id.0).shape = next;
    }

    pub fn is_extensible(&self, obj_id: ObjectId) -> bool {
        let shape = self.objects.get(obj_id.0).shape;
        self.shapes.is_extensible(shape)
    }

    pub fn seal_object(&mut self, obj_id: ObjectId) {
        let shape = self.objects.get(obj_id.0).shape;
        let sealed = self.shapes.seal_shape(shape);
        self.objects.get_mut(obj_id.0).shape = sealed;
    }

    pub fn is_sealed(&self, obj_id: ObjectId) -> bool {
        let shape = self.objects.get(obj_id.0).shape;
        self.shapes.is_sealed(shape)
    }

    pub fn own_all_atoms(&self, obj_id: ObjectId) -> Vec<AtomId> {
        let rec = self.objects.get(obj_id.0);
        let shape = self.shapes.get(rec.shape);
        let mut out = Vec::new();
        for e in &shape.entries {
            if let PropKey::Atom(a) = e.key {
                out.push(a);
            }
        }
        out
    }

    pub fn own_symbol_keys(&self, obj_id: ObjectId) -> Vec<SymbolId> {
        let rec = self.objects.get(obj_id.0);
        let shape = self.shapes.get(rec.shape);
        let mut out = Vec::new();
        for e in &shape.entries {
            if let PropKey::Symbol(s) = e.key {
                out.push(s);
            }
        }
        out
    }

    pub fn own_enumerable_atoms(&self, obj_id: ObjectId) -> Vec<AtomId> {
        let rec = self.objects.get(obj_id.0);
        let shape = self.shapes.get(rec.shape);
        let mut out = Vec::new();
        for e in &shape.entries {
            if e.flags.is_enumerable() {
                if let PropKey::Atom(a) = e.key {
                    out.push(a);
                }
            }
        }
        out
    }

    pub fn all_enumerable_atoms(&self, obj_id: ObjectId) -> Vec<AtomId> {
        let mut seen = Vec::new();
        let mut cur = Some(obj_id);
        let mut hops = 0usize;
        while let Some(id) = cur {
            if hops > 1024 {
                break;
            }
            let rec = self.objects.get(id.0);
            let shape = self.shapes.get(rec.shape);
            for e in &shape.entries {
                if e.flags.is_enumerable() {
                    if let PropKey::Atom(a) = e.key {
                        if !seen.contains(&a) {
                            seen.push(a);
                        }
                    }
                }
            }
            cur = shape.prototype;
            hops += 1;
        }
        seen
    }

    pub fn is_exotic_id_live(&self, id: ExoticId) -> bool {
        self.exotics.is_live(id.0)
    }

    #[inline]
    pub fn live_object_count(&self) -> usize {
        self.objects.live_count()
    }

    #[inline]
    pub fn total_live_allocations(&self) -> usize {
        self.objects.live_count()
            + self.arrays.live_count()
            + self.functions.live_count()
            + self.upvalues.live_count()
            + self.strings.live_count()
            + self.bigints.live_count()
            + self.host_objects.live_count()
            + self.accessors.live_count()
            + self.exotics.live_count()
            + self.async_frames.live_count()
            + self.buffers.live_count()
    }
}
