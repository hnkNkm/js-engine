use std::cell::RefCell;
use std::collections::VecDeque;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

use js_bytecode::FunctionProto;
use js_common::AtomId;

use crate::arena::{
    AccessorId, ArrayId, AsyncFrameId, BigIntId, BufferId, ExoticId, FunctionId, HostObjectId,
    MarkColor, NativeFnId, ObjectId, PropStorageId, RealmId, ShapeId, StringId, SweepMode,
    SymbolId, TypedArena, UpvalueId,
};
use crate::bigint::JsBigInt;
use crate::builtins::collections::{MapRecord, SetRecord};
use crate::builtins::generator::ResumeMode;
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
pub struct AsyncGeneratorRequest {
    pub promise: ObjectId,
    pub mode: ResumeMode,
    pub arg: JsValue,
}

#[derive(Clone, Debug)]
pub struct GeneratorState {
    pub status: GeneratorStatus,
    pub proto_id: u32,
    pub func_val: JsValue,
    pub realm: RealmId,
    pub is_async: bool,
    pub pc: usize,
    pub resume_reg: usize,
    /// For a suspended `yield*`, the register receiving the resumption kind
    /// (0 = next, 1 = throw, 2 = return).
    pub resume_mode_reg: Option<usize>,
    pub regs: Vec<JsValue>,
    pub this_val: JsValue,
    pub upvalues: Vec<UpvalueId>,
    pub raw_args: Vec<JsValue>,
    pub requests: VecDeque<AsyncGeneratorRequest>,
    pub current_request: Option<ObjectId>,
    pub suspended_upvalues: Vec<(usize, UpvalueId)>,
}

#[derive(Clone, Debug, Default)]
pub struct BufferData {
    pub bytes: Vec<u8>,
    /// `Some(max)` for resizable ArrayBuffer / growable SharedArrayBuffer.
    pub max_byte_len: Option<usize>,
    pub shared: bool,
    pub detached: bool,
}

impl BufferData {
    pub fn fixed(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            max_byte_len: None,
            shared: false,
            detached: false,
        }
    }

    pub fn resizable(bytes: Vec<u8>, max_byte_len: usize) -> Self {
        Self {
            bytes,
            max_byte_len: Some(max_byte_len),
            shared: false,
            detached: false,
        }
    }

    pub fn shared(bytes: Vec<u8>, max_byte_len: Option<usize>) -> Self {
        Self {
            bytes,
            max_byte_len,
            shared: true,
            detached: false,
        }
    }

    pub fn current_len(&self) -> usize {
        if self.detached {
            0
        } else {
            self.bytes.len()
        }
    }

    pub fn is_resizable(&self) -> bool {
        !self.shared && self.max_byte_len.is_some()
    }

    pub fn is_growable_shared(&self) -> bool {
        self.shared && self.max_byte_len.is_some()
    }
}

impl Deref for BufferData {
    type Target = Vec<u8>;

    fn deref(&self) -> &Self::Target {
        &self.bytes
    }
}

impl DerefMut for BufferData {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.bytes
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WeakKey {
    Object(ObjectId),
    Array(ArrayId),
    Function(FunctionId),
    NativeFn(NativeFnId),
    HostObject(HostObjectId),
    Symbol(SymbolId),
}

impl WeakKey {
    pub fn from_value(heap: &Heap, val: JsValue) -> Option<Self> {
        if let Some(id) = val.as_object() {
            Some(WeakKey::Object(id))
        } else if let Some(id) = val.as_array() {
            Some(WeakKey::Array(id))
        } else if let Some(id) = val.as_function() {
            Some(WeakKey::Function(id))
        } else if let Some(id) = val.as_native_fn() {
            Some(WeakKey::NativeFn(id))
        } else if let Some(id) = val.as_host_object() {
            Some(WeakKey::HostObject(id))
        } else if let Some(id) = val.as_symbol() {
            let entry = heap.symbol_entry(id)?;
            if entry.registry_key.is_none() {
                Some(WeakKey::Symbol(id))
            } else {
                None
            }
        } else {
            None
        }
    }

    pub fn to_value(self) -> JsValue {
        match self {
            WeakKey::Object(id) => JsValue::from_object(id),
            WeakKey::Array(id) => JsValue::from_array(id),
            WeakKey::Function(id) => JsValue::from_function(id),
            WeakKey::NativeFn(id) => JsValue::from_native_fn(id),
            WeakKey::HostObject(id) => JsValue::from_host_object(id),
            WeakKey::Symbol(id) => JsValue::from_symbol(id),
        }
    }
}

#[derive(Clone, Debug)]
pub enum ExoticData {
    Error {
        name: AtomId,
    },
    Date(f64),
    Promise(PromiseRecord),
    Generator(Box<GeneratorState>),
    AsyncFromSyncIterator {
        iterator: JsValue,
        next_method: JsValue,
    },
    RegExp(Box<CompiledRegExp>),
    Map(MapRecord),
    Set(SetRecord),
    WeakMap(Vec<(WeakKey, JsValue)>),
    WeakSet(Vec<WeakKey>),
    WeakRef(Option<WeakKey>),
    FinalizationRegistry(FinalizationRegistryRecord),
    SharedArrayBuffer(BufferId),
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
        auto_length: bool,
    },
    HtmlDda,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuspendedAsyncKind {
    Await,
    Yield,
    Return,
}

#[derive(Clone, Debug)]
pub struct FinalizationRegistration {
    pub target: WeakKey,
    pub held_value: JsValue,
    pub unregister_token: Option<WeakKey>,
}

#[derive(Clone, Debug)]
pub struct FinalizationRegistryRecord {
    pub cleanup_callback: JsValue,
    pub realm: RealmId,
    pub registrations: Vec<FinalizationRegistration>,
}

#[derive(Clone, Debug)]
pub struct SuspendedAsyncFrame {
    pub proto_id: u32,
    pub func_val: JsValue,
    pub realm: RealmId,
    pub pc: usize,
    pub resume_reg: usize,
    /// For a suspended `yield*`, the register receiving the resumption kind
    /// (0 = next, 1 = throw, 2 = return).
    pub resume_mode_reg: Option<usize>,
    pub regs: Vec<JsValue>,
    pub this_val: JsValue,
    pub new_target: JsValue,
    pub this_cell: Option<UpvalueId>,
    pub super_init_cell: Option<UpvalueId>,
    pub this_placeholder_cell: Option<UpvalueId>,
    pub upvalues: Vec<UpvalueId>,
    pub raw_args: Vec<JsValue>,
    /// Settlement promise for async functions/modules; `None` for async
    /// generator frames (which settle `current_request` instead).
    pub promise: Option<ObjectId>,
    pub module_ns: Option<ObjectId>,
    pub generator_id: Option<ObjectId>,
    pub kind: SuspendedAsyncKind,
    /// Open upvalues captured from this frame, stored as (register offset,
    /// upvalue id) so they can be re-opened on resume.
    pub suspended_upvalues: Vec<(usize, UpvalueId)>,
}

#[derive(Clone, Debug)]
pub enum NativeKind {
    Plain(NativeFn),
    PromiseSettler {
        promise: ObjectId,
        is_reject: bool,
        guard: ObjectId,
    },
    PromiseAllStep {
        results: ArrayId,
        remaining: ObjectId,
        resolve: JsValue,
        index: usize,
        guard: ObjectId,
    },
    PromiseAllSettledStep {
        results: ArrayId,
        remaining: ObjectId,
        resolve: JsValue,
        index: usize,
        is_reject: bool,
        guard: ObjectId,
    },
    PromiseAnyRejectStep {
        errors: ArrayId,
        remaining: ObjectId,
        index: usize,
        reject: JsValue,
        guard: ObjectId,
    },
    PromiseFinallyClosure {
        callback: JsValue,
        ctor: JsValue,
        is_reject: bool,
    },
    PromiseFinallyValue {
        value: JsValue,
        is_reject: bool,
    },
    Bound {
        target: JsValue,
        bound_this: JsValue,
        bound_args: Vec<JsValue>,
    },
    ModuleImportFulfill {
        promise: ObjectId,
    },
    PromiseCapabilityExecutor {
        holder: ObjectId,
    },
    ReturnCompletion {
        value: JsValue,
    },
    AsyncFromSyncOnFulfill {
        done: bool,
    },
    AsyncFromSyncOnReject {
        iterator: JsValue,
        close: bool,
    },
    EvalBindingGet {
        uv: UpvalueId,
        is_cell: bool,
        name: AtomId,
    },
    EvalBindingSet {
        uv: UpvalueId,
        is_cell: bool,
        is_const: bool,
        is_function_name: bool,
        name: AtomId,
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
    /// Present-hole bitmap for sparse arrays. Empty for dense arrays; when
    /// non-empty it is kept in lockstep with `elements`.
    pub holes: Vec<bool>,
}

impl JsArray {
    #[inline]
    pub fn is_hole(&self, idx: usize) -> bool {
        self.holes.get(idx).copied().unwrap_or(false)
            && self
                .elements
                .get(idx)
                .is_some_and(|value| value.is_undefined())
    }

    fn sync_holes(&mut self) {
        if !self.holes.is_empty() && self.holes.len() < self.elements.len() {
            self.holes.resize(self.elements.len(), false);
        }
    }

    pub fn set_index(&mut self, idx: usize, val: JsValue) {
        let old_len = self.elements.len();
        if idx >= old_len {
            if idx > old_len || !self.holes.is_empty() {
                if self.holes.is_empty() {
                    self.holes.resize(old_len, false);
                } else {
                    self.sync_holes();
                }
                if idx > old_len {
                    self.holes.resize(idx, true);
                }
                self.elements.resize(idx + 1, JsValue::UNDEFINED);
                self.holes.push(false);
            } else {
                self.elements.push(val);
                return;
            }
        } else if !self.holes.is_empty() {
            self.sync_holes();
            self.holes[idx] = false;
        }
        self.elements[idx] = val;
    }

    pub fn set_len(&mut self, new_len: usize) {
        let old_len = self.elements.len();
        if new_len < old_len {
            self.elements.truncate(new_len);
            if !self.holes.is_empty() {
                self.holes.truncate(new_len);
            }
        } else if new_len > old_len {
            if self.holes.is_empty() {
                self.holes.resize(old_len, false);
            } else {
                self.sync_holes();
            }
            self.holes.resize(new_len, true);
            self.elements.resize(new_len, JsValue::UNDEFINED);
        }
    }

    pub fn mark_hole(&mut self, idx: usize) {
        if idx >= self.elements.len() {
            return;
        }
        if self.holes.is_empty() {
            self.holes.resize(self.elements.len(), false);
        } else {
            self.sync_holes();
        }
        self.holes[idx] = true;
        self.elements[idx] = JsValue::UNDEFINED;
    }

    pub fn push_present(&mut self, val: JsValue) {
        self.sync_holes();
        if !self.holes.is_empty() {
            self.holes.push(false);
        }
        self.elements.push(val);
    }

    pub fn push_hole(&mut self) {
        if self.holes.is_empty() {
            self.holes.resize(self.elements.len(), false);
        } else {
            self.sync_holes();
        }
        self.holes.push(true);
        self.elements.push(JsValue::UNDEFINED);
    }

    pub fn extend_present(&mut self, values: &[JsValue]) {
        self.sync_holes();
        if !self.holes.is_empty() {
            self.holes.resize(self.elements.len() + values.len(), false);
        }
        self.elements.extend_from_slice(values);
    }
}

/// Parses a canonical non-negative array/string integer index key:
/// decimal digits only, no leading zeros (except "0"), and at most 2^32 - 2.
pub(crate) fn parse_canonical_index(key: &str) -> Option<usize> {
    let bytes = key.as_bytes();
    if bytes.is_empty() || !bytes.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if bytes.len() > 1 && bytes[0] == b'0' {
        return None;
    }
    let value = key.parse::<u64>().ok()?;
    if value > u32::MAX as u64 - 1 {
        return None;
    }
    usize::try_from(value).ok()
}

#[derive(Clone, Copy, Debug)]
pub enum LexicalThis {
    Value(JsValue),
    Cell(UpvalueId),
}

#[derive(Clone, Debug)]
pub struct JsFunction {
    pub proto_id: u32,
    pub upvalues: Vec<UpvalueId>,
    pub realm: RealmId,
    pub backing_object: Option<ObjectId>,
    pub prototype_prop: Option<ObjectId>,
    pub home_object: Option<ObjectId>,
    /// Arrow functions capture the defining lexical `this` binding here.
    pub lexical_this: Option<LexicalThis>,
    /// Arrow functions capture the defining frame's `new.target` here.
    pub lexical_new_target: JsValue,
    /// Arrow functions capture the defining constructor (for `super()`).
    pub lexical_super_owner: Option<FunctionId>,
    /// Shared cell tracking whether the derived constructor's `this` binding
    /// has already been initialized by `super()`.
    pub lexical_super_init: Option<UpvalueId>,
    /// Shared cell holding the pre-allocated derived-constructor `this`
    /// placeholder used when invoking super constructors while `this` is TDZ.
    pub lexical_this_placeholder: Option<UpvalueId>,
    pub is_constructor: bool,
    pub prototype_writable: bool,
    /// True for classes declared with `extends null`, whose super constructor
    /// is not callable.
    pub super_is_null: bool,
    pub name_override: Option<AtomId>,
    pub name_deleted: bool,
    pub length_deleted: bool,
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

fn collected_native_fn(
    _rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Err(VmError::TypeError(
        "native function is no longer alive".into(),
    ))
}

pub struct NativeFunctionEntry {
    pub name: AtomId,
    pub kind: NativeKind,
    pub backing_object: Option<ObjectId>,
    pub is_constructor: bool,
    pub is_eval: bool,
    pub length: u8,
    pub name_deleted: bool,
    pub length_deleted: bool,
    pub live: bool,
    pub color: MarkColor,
}

/// GC-managed table of native function entries. Slots are never removed from
/// the backing `Vec` (so `NativeFnId` indices remain addressable for safe
/// lookups), but dead slots are reused via a free list and hold only inert
/// placeholder values.
pub struct NativeFnTable {
    entries: Vec<NativeFunctionEntry>,
    free_list: Vec<u32>,
    live_count: usize,
    sweep_mode: SweepMode,
}

impl NativeFnTable {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            free_list: Vec::new(),
            live_count: 0,
            sweep_mode: SweepMode::Normal,
        }
    }

    fn alloc(&mut self, mut entry: NativeFunctionEntry) -> u32 {
        self.live_count += 1;
        let idx = if let Some(idx) = self.free_list.pop() {
            let idx = idx as usize;
            entry.live = true;
            entry.color = self.sweep_mode.alloc_color(idx);
            self.entries[idx] = entry;
            idx
        } else {
            let idx = self.entries.len();
            entry.live = true;
            entry.color = self.sweep_mode.alloc_color(idx);
            self.entries.push(entry);
            idx
        };
        idx as u32
    }

    #[inline]
    pub fn get(&self, idx: usize) -> Option<&NativeFunctionEntry> {
        self.entries.get(idx)
    }

    #[inline]
    pub fn get_live(&self, idx: usize) -> Option<&NativeFunctionEntry> {
        self.entries.get(idx).filter(|entry| entry.live)
    }

    #[inline]
    pub fn get_live_mut(&mut self, idx: usize) -> Option<&mut NativeFunctionEntry> {
        self.entries.get_mut(idx).filter(|entry| entry.live)
    }

    #[inline]
    pub fn is_live(&self, idx: usize) -> bool {
        self.entries.get(idx).is_some_and(|entry| entry.live)
    }

    #[inline]
    pub fn live_count(&self) -> usize {
        self.live_count
    }

    pub fn iter_live_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| entry.live.then_some(i as u32))
    }

    pub(crate) fn begin_sweep(&mut self) {
        self.sweep_mode = SweepMode::Pending;
    }

    pub(crate) fn finish_sweep(&mut self) {
        self.sweep_mode = SweepMode::Normal;
    }

    pub(crate) fn sweep_prefix(&mut self, cursor: &mut usize, max_slots: usize) -> (usize, bool) {
        let len = self.entries.len();
        if *cursor >= len {
            *cursor = 0;
            self.sweep_mode = SweepMode::Done;
            return (0, true);
        }
        let start = *cursor;
        let max_slots = max_slots.max(1);
        let end = start.saturating_add(max_slots).min(len);
        self.sweep_mode = SweepMode::InProgress(start);
        for idx in start..end {
            let entry = &mut self.entries[idx];
            if !entry.live {
                continue;
            }
            if entry.color == MarkColor::White {
                entry.live = false;
                entry.color = MarkColor::White;
                entry.name = AtomId::EMPTY;
                entry.kind = NativeKind::Plain(collected_native_fn);
                entry.backing_object = None;
                entry.is_constructor = false;
                entry.is_eval = false;
                self.free_list.push(idx as u32);
                self.live_count -= 1;
            } else {
                entry.color = MarkColor::White;
            }
        }
        if end >= len {
            *cursor = 0;
            self.sweep_mode = SweepMode::Done;
            (end - start, true)
        } else {
            *cursor = end;
            self.sweep_mode = SweepMode::InProgress(end);
            (end - start, false)
        }
    }
}

static DEAD_NATIVE_FN_ENTRY: NativeFunctionEntry = NativeFunctionEntry {
    name: AtomId::EMPTY,
    kind: NativeKind::Plain(collected_native_fn),
    backing_object: None,
    is_constructor: false,
    is_eval: false,
    length: 0,
    name_deleted: false,
    length_deleted: false,
    live: false,
    color: MarkColor::White,
};

impl std::ops::Index<usize> for NativeFnTable {
    type Output = NativeFunctionEntry;

    fn index(&self, idx: usize) -> &Self::Output {
        self.entries.get(idx).unwrap_or(&DEAD_NATIVE_FN_ENTRY)
    }
}

pub struct Heap {
    pub objects: TypedArena<ObjectRecord>,
    pub prop_slots: TypedArena<PropertySlots>,
    pub accessors: TypedArena<AccessorPair>,
    pub exotics: TypedArena<ExoticData>,
    pub async_frames: TypedArena<SuspendedAsyncFrame>,
    pub buffers: TypedArena<BufferData>,
    pub arrays: TypedArena<JsArray>,
    pub functions: TypedArena<JsFunction>,
    pub upvalues: TypedArena<JsUpvalue>,
    pub strings: TypedArena<JsHeapString>,
    pub bigints: TypedArena<JsBigInt>,
    pub host_objects: TypedArena<Rc<RefCell<dyn HostObject>>>,
    pub native_fns: NativeFnTable,
    pub symbols: TypedArena<SymbolEntry>,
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
        let mut symbols = TypedArena::new();
        for (expected, description) in [
            SymbolId::ITERATOR,
            SymbolId::TO_STRING_TAG,
            SymbolId::TO_PRIMITIVE,
            SymbolId::HAS_INSTANCE,
            SymbolId::IS_CONCAT_SPREADABLE,
            SymbolId::ASYNC_ITERATOR,
            SymbolId::SPECIES,
        ]
        .into_iter()
        .zip([
            AtomId::ITERATOR,
            AtomId::TO_STRING_TAG,
            AtomId::TO_PRIMITIVE,
            AtomId::HAS_INSTANCE,
            AtomId::IS_CONCAT_SPREADABLE,
            AtomId::ASYNC_ITERATOR,
            AtomId::SPECIES,
        ]) {
            let id = symbols.alloc(SymbolEntry {
                description: Some(description),
                registry_key: None,
            });
            debug_assert_eq!(id, expected.0);
        }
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
            native_fns: NativeFnTable::new(),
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
        self.alloc_array_with_holes(elements, Vec::new())
    }

    pub fn alloc_array_with_holes(&mut self, elements: Vec<JsValue>, holes: Vec<bool>) -> ArrayId {
        self.allocs_since_gc += 1;
        ArrayId(self.arrays.alloc(JsArray {
            elements,
            props: None,
            frozen: false,
            holes,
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

    /// Creates an array backing object with an explicit prototype. Used for
    /// Array subclasses so the array exotic's [[Prototype]] is the subclass
    /// prototype from creation time.
    pub fn ensure_array_backing_object_with_proto(
        &mut self,
        arr_id: ArrayId,
        prototype: Option<ObjectId>,
    ) -> ObjectId {
        if let Some(existing) = self.arrays.get(arr_id.0).props {
            return existing;
        }
        let obj = self.alloc_object(prototype);
        self.arrays.get_mut(arr_id.0).props = Some(obj);
        self.write_barrier(JsValue::from_object(obj));
        if let Some(proto) = prototype {
            self.write_barrier(JsValue::from_object(proto));
        }
        obj
    }

    pub fn alloc_function(
        &mut self,
        proto_id: u32,
        upvalues: Vec<UpvalueId>,
        realm: RealmId,
    ) -> FunctionId {
        let (is_constructor, prototype_writable) = self
            .protos
            .get(proto_id as usize)
            .map(|proto| (proto.is_constructor(), proto.prototype_writable()))
            .unwrap_or((false, true));
        self.allocs_since_gc += 1;
        FunctionId(self.functions.alloc(JsFunction {
            proto_id,
            upvalues,
            realm,
            backing_object: None,
            prototype_prop: None,
            home_object: None,
            lexical_this: None,
            lexical_new_target: JsValue::UNDEFINED,
            lexical_super_owner: None,
            lexical_super_init: None,
            lexical_this_placeholder: None,
            is_constructor,
            prototype_writable,
            super_is_null: false,
            name_override: None,
            name_deleted: false,
            length_deleted: false,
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
        self.allocs_since_gc += 1;
        SymbolId(self.symbols.alloc(SymbolEntry {
            description,
            registry_key,
        }))
    }

    #[inline]
    pub fn symbol_entry(&self, id: SymbolId) -> Option<&SymbolEntry> {
        if self.symbols.is_live(id.0) {
            Some(self.symbols.get(id.0))
        } else {
            None
        }
    }

    #[inline]
    pub fn set_symbol_description(&mut self, id: SymbolId, description: Option<AtomId>) {
        if self.symbols.is_live(id.0) {
            self.symbols.get_mut(id.0).description = description;
        }
    }

    #[inline]
    pub fn symbols_live_count(&self) -> usize {
        self.symbols.live_count()
    }

    fn alloc_native_entry(&mut self, entry: NativeFunctionEntry) -> NativeFnId {
        self.allocs_since_gc += 1;
        NativeFnId(self.native_fns.alloc(entry))
    }

    pub fn register_native_fn(&mut self, name: AtomId, func: NativeFn) -> NativeFnId {
        self.alloc_native_entry(NativeFunctionEntry {
            name,
            kind: NativeKind::Plain(func),
            backing_object: None,
            is_constructor: false,
            is_eval: false,
            length: 0,
            name_deleted: false,
            length_deleted: false,
            live: false,
            color: MarkColor::White,
        })
    }

    pub fn register_native_ctor(&mut self, name: AtomId, func: NativeFn) -> NativeFnId {
        self.alloc_native_entry(NativeFunctionEntry {
            name,
            kind: NativeKind::Plain(func),
            backing_object: None,
            is_constructor: true,
            is_eval: false,
            length: 0,
            name_deleted: false,
            length_deleted: false,
            live: false,
            color: MarkColor::White,
        })
    }

    pub fn register_native_kind(&mut self, name: AtomId, kind: NativeKind) -> NativeFnId {
        self.register_native_kind_with_ctor(name, kind, false)
    }

    pub fn register_native_kind_with_length(
        &mut self,
        name: AtomId,
        kind: NativeKind,
        length: u8,
    ) -> NativeFnId {
        let id = self.register_native_kind(name, kind);
        self.set_native_fn_length(id, length);
        id
    }

    pub fn register_native_kind_with_ctor(
        &mut self,
        name: AtomId,
        kind: NativeKind,
        is_constructor: bool,
    ) -> NativeFnId {
        self.alloc_native_entry(NativeFunctionEntry {
            name,
            kind,
            backing_object: None,
            is_constructor,
            is_eval: false,
            length: 0,
            name_deleted: false,
            length_deleted: false,
            live: false,
            color: MarkColor::White,
        })
    }

    pub fn mark_native_fn_is_eval(&mut self, id: NativeFnId) {
        if let Some(entry) = self.native_fn_mut(id) {
            entry.is_eval = true;
        }
    }

    pub fn set_native_fn_length(&mut self, id: NativeFnId, length: u8) {
        if let Some(entry) = self.native_fn_mut(id) {
            entry.length = length;
        }
    }

    #[inline]
    pub fn native_fn(&self, id: NativeFnId) -> Option<&NativeFunctionEntry> {
        self.native_fns.get_live(id.0 as usize)
    }

    #[inline]
    pub fn native_fn_mut(&mut self, id: NativeFnId) -> Option<&mut NativeFunctionEntry> {
        self.native_fns.get_live_mut(id.0 as usize)
    }

    #[inline]
    pub fn native_fns_live_count(&self) -> usize {
        self.native_fns.live_count()
    }

    pub fn alloc_async_frame(&mut self, frame: SuspendedAsyncFrame) -> AsyncFrameId {
        self.allocs_since_gc += 1;
        AsyncFrameId(self.async_frames.alloc(frame))
    }

    pub fn alloc_buffer(&mut self, bytes: Vec<u8>) -> BufferId {
        self.alloc_buffer_data(BufferData::fixed(bytes))
    }

    pub fn alloc_buffer_data(&mut self, data: BufferData) -> BufferId {
        self.allocs_since_gc += 1;
        BufferId(self.buffers.alloc(data))
    }

    /// Tri-color write barrier recorded while incremental marking is active.
    #[inline]
    pub fn write_barrier(&mut self, val: JsValue) {
        if self.incremental_active
            && (val.is_object()
                || val.is_array()
                || val.is_js_function()
                || val.is_native_fn()
                || val.is_symbol()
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
        let existing = self
            .native_fn(nf_id)
            .unwrap_or_else(|| panic!("dangling native fn id {}", nf_id.0))
            .backing_object;
        if let Some(existing) = existing {
            return existing;
        }
        let obj = self.alloc_object(Some(object_proto));
        self.native_fn_mut(nf_id)
            .expect("native function entry disappeared")
            .backing_object = Some(obj);
        self.write_barrier(JsValue::from_object(obj));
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
        if let PropKey::Symbol(sym) = key {
            self.write_barrier(JsValue::from_symbol(sym));
        }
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

    /// Updates an existing own data property value, ignoring its writable flag.
    /// Used internally to keep module namespace data properties synchronized
    /// with live binding cells.
    pub fn force_set_own_property_value(
        &mut self,
        obj_id: ObjectId,
        key: PropKey,
        value: JsValue,
    ) -> bool {
        self.write_barrier(value);
        let rec = *self.objects.get(obj_id.0);
        let Some(entry) = self.shapes.lookup_entry(rec.shape, key) else {
            return false;
        };
        if entry.flags.is_accessor() {
            return false;
        }
        self.prop_slots.get_mut(rec.slots.0).values[entry.offset as usize] = value;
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
        if let PropKey::Symbol(sym) = key {
            self.write_barrier(JsValue::from_symbol(sym));
        }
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

    pub(crate) fn begin_sweep_all(&mut self) {
        self.objects.begin_sweep();
        self.prop_slots.begin_sweep();
        self.accessors.begin_sweep();
        self.exotics.begin_sweep();
        self.async_frames.begin_sweep();
        self.buffers.begin_sweep();
        self.arrays.begin_sweep();
        self.functions.begin_sweep();
        self.upvalues.begin_sweep();
        self.strings.begin_sweep();
        self.bigints.begin_sweep();
        self.host_objects.begin_sweep();
        self.native_fns.begin_sweep();
        self.symbols.begin_sweep();
    }

    pub(crate) fn finish_sweep_all(&mut self) {
        self.objects.finish_sweep();
        self.prop_slots.finish_sweep();
        self.accessors.finish_sweep();
        self.exotics.finish_sweep();
        self.async_frames.finish_sweep();
        self.buffers.finish_sweep();
        self.arrays.finish_sweep();
        self.functions.finish_sweep();
        self.upvalues.finish_sweep();
        self.strings.finish_sweep();
        self.bigints.finish_sweep();
        self.host_objects.finish_sweep();
        self.native_fns.finish_sweep();
        self.symbols.finish_sweep();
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
            + self.native_fns.live_count()
            + self.symbols.live_count()
    }
}
