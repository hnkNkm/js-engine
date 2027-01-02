use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use js_bytecode::{
    compile_eval_program, compile_module, compile_program, disassemble_chunk,
    eval_var_declared_names, BytecodeChunk, Constant, EvalSource, OpCode,
};
use js_common::{AtomId, AtomTable};
use js_syntax::{parse_module, parse_script_with_strict, AstArena};

use crate::arena::{
    AccessorId, ArrayId, AsyncFrameId, BigIntId, BufferId, ExoticId, FunctionId, HostObjectId,
    MarkColor, NativeFnId, ObjectId, RealmId, StringId, SymbolId, UpvalueId,
};
use crate::bigint::JsBigInt;
use crate::builtins::error::make_error;
use crate::builtins::generator::{make_iter_result, set_generator_completed, ResumeMode};
use crate::builtins::install_default_builtins;
use crate::builtins::number_math::to_number_strict;
use crate::builtins::promise::{
    alloc_promise, attach_reaction, fulfill_promise, promise_realm, promise_resolve_value,
    reject_promise, resolve_promise, PromiseReaction, PromiseState,
};
use crate::embedder::{
    GlobalLexicalBinding, HostHooks, HostObject, HostPropertyDescriptor, InterruptHandle,
    MicrotaskJob, MicrotaskQueue, ModuleExportEntry, ModuleRecord, RealmData, StdoutHostHooks,
    VmError,
};
use crate::gc::{GcNode, TraceSink, Tracer};
use crate::heap::{
    AsyncGeneratorRequest, ExoticData, GeneratorState, GeneratorStatus, Heap, LexicalThis,
    NativeKind, ObjectRecord, SuspendedAsyncFrame, SuspendedAsyncKind, UpvalueState, WeakKey,
};
use crate::shape::{PropKey, PropertyFlags};
use crate::string::JsHeapString;
use crate::value::JsValue;

const DEFAULT_MAX_FUEL: u64 = 10_000_000;
const DEFAULT_MAX_CALL_STACK_DEPTH: usize = 1024;
const WORK_TICK_INTERVAL: usize = 1024;
/// Hard cap for a single JS-originated allocation (Array elements, string
/// output, ArrayBuffer/TypedArray bytes). This keeps absurd lengths from
/// aborting the process while remaining well above normal large-ish workloads.
pub(crate) const MAX_SINGLE_ALLOC_BYTES: usize = 512 * 1024 * 1024;

#[derive(Clone, Debug)]
struct CallFrame {
    proto_id: u32,
    func_val: JsValue,
    realm: RealmId,
    pc: usize,
    reg_base: usize,
    max_regs: usize,
    ret_reg: usize,
    this_val: JsValue,
    new_target: JsValue,
    upvalues: Vec<UpvalueId>,
    raw_args: Vec<JsValue>,
    async_promise: Option<ObjectId>,
    active_generator: Option<ObjectId>,
    is_top: bool,
    is_construct: bool,
    is_super_construct: bool,
    module_ns: Option<ObjectId>,
    module_entry_initial: bool,
    this_cell: Option<UpvalueId>,
    super_init_cell: Option<UpvalueId>,
    super_bind_throws: bool,
    this_placeholder_cell: Option<UpvalueId>,
}

#[derive(Debug, Default)]
struct SweepState {
    started: bool,
    arena: usize,
    cursor: usize,
}

const SWEEP_ARENA_COUNT: usize = 14;

fn weak_key_is_black(heap: &Heap, key: WeakKey) -> bool {
    match key {
        WeakKey::Object(id) => {
            heap.objects.is_live(id.0) && heap.objects.color(id.0) == MarkColor::Black
        }
        WeakKey::Array(id) => {
            heap.arrays.is_live(id.0) && heap.arrays.color(id.0) == MarkColor::Black
        }
        WeakKey::Function(id) => {
            heap.functions.is_live(id.0) && heap.functions.color(id.0) == MarkColor::Black
        }
        WeakKey::NativeFn(id) => heap
            .native_fn(id)
            .is_some_and(|entry| entry.color == MarkColor::Black),
        WeakKey::HostObject(id) => {
            heap.host_objects.is_live(id.0) && heap.host_objects.color(id.0) == MarkColor::Black
        }
        WeakKey::Symbol(id) => {
            heap.symbols.is_live(id.0) && heap.symbols.color(id.0) == MarkColor::Black
        }
    }
}

#[derive(Debug, Default)]
enum GcPhase {
    #[default]
    Idle,
    Marking(Tracer),
    Sweeping(SweepState),
}

struct PreparedModule {
    namespace: ObjectId,
    chunk: BytecodeChunk,
    canonical_id: String,
    import_meta: ObjectId,
}

enum ModuleResolution {
    Cached(ObjectId),
    Fresh(PreparedModule),
}

pub struct Runtime {
    pub atoms: AtomTable,
    pub heap: Heap,
    pub realms: Vec<RealmData>,
    pub hooks: Box<dyn HostHooks>,
    pub microtasks: MicrotaskQueue,
    scheduled_tasks: HashMap<(u32, u64), JsValue>,
    pub interrupt: InterruptHandle,
    pub max_fuel: u64,
    pub max_call_stack_depth: usize,
    pub last_disasm: Option<String>,
    regs: Vec<JsValue>,
    frames: Vec<CallFrame>,
    open_upvalues: Vec<(usize, UpvalueId)>,
    pub(crate) roots: Vec<JsValue>,
    module_stack: Vec<(String, ObjectId, ObjectId)>,
    gc_phase: GcPhase,
    fuel: u64,
    interrupt_poll_counter: u32,
    rng_state: u64,
    in_rejection_tracker: bool,
    native_call_is_construct: bool,
    native_new_target: JsValue,
    pending_generator_return: Option<JsValue>,
    pub(crate) string_object_atom: AtomId,
    primitive_object_atom: AtomId,
}

impl Default for Runtime {
    fn default() -> Self {
        Self::new(Box::new(StdoutHostHooks))
    }
}

impl Runtime {
    pub fn new(hooks: Box<dyn HostHooks>) -> Self {
        let mut atoms = AtomTable::new();
        let string_object_atom = atoms.intern("\0string");
        let primitive_object_atom = atoms.intern("\0primitive");
        let mut rt = Self {
            atoms,
            heap: Heap::new(),
            realms: Vec::new(),
            hooks,
            microtasks: MicrotaskQueue::new(),
            scheduled_tasks: HashMap::new(),
            interrupt: InterruptHandle::new(),
            max_fuel: DEFAULT_MAX_FUEL,
            max_call_stack_depth: DEFAULT_MAX_CALL_STACK_DEPTH,
            last_disasm: None,
            regs: Vec::with_capacity(256),
            frames: Vec::with_capacity(32),
            open_upvalues: Vec::new(),
            roots: Vec::new(),
            module_stack: Vec::new(),
            gc_phase: GcPhase::Idle,
            fuel: DEFAULT_MAX_FUEL,
            interrupt_poll_counter: 0,
            rng_state: 0x9E37_79B9_7F4A_7C15,
            in_rejection_tracker: false,
            native_call_is_construct: false,
            native_new_target: JsValue::UNDEFINED,
            pending_generator_return: None,
            string_object_atom,
            primitive_object_atom,
        };
        let _default_realm = rt.create_realm();
        rt
    }

    /// Creates a realm. Destroyed realm slots are reused (except the default
    /// realm 0, which cannot be destroyed) to keep the realm table bounded.
    pub fn create_realm(&mut self) -> RealmId {
        let reuse_index = self.realms.iter().position(|realm| realm.destroyed);
        let id = match reuse_index {
            Some(idx) => RealmId(idx as u32),
            None => RealmId(u32::try_from(self.realms.len()).expect("too many realms")),
        };
        let object_proto = self.heap.alloc_object(None);
        let array_proto = self.heap.alloc_object(Some(object_proto));
        let string_proto = self.heap.alloc_object(Some(object_proto));
        let number_proto = self.heap.alloc_object(Some(object_proto));
        let boolean_proto = self.heap.alloc_object(Some(object_proto));
        let symbol_proto = self.heap.alloc_object(Some(object_proto));
        let bigint_proto = self.heap.alloc_object(Some(object_proto));
        let function_proto = self.heap.alloc_object(Some(object_proto));
        let generator_proto = self.heap.alloc_object(Some(object_proto));
        let async_iterator_proto = self.heap.alloc_object(Some(object_proto));
        let async_generator_proto = self.heap.alloc_object(Some(async_iterator_proto));
        let async_from_sync_iterator_proto = self.heap.alloc_object(Some(async_iterator_proto));
        let date_proto = self.heap.alloc_object(Some(object_proto));
        let promise_proto = self.heap.alloc_object(Some(object_proto));
        let regexp_proto = self.heap.alloc_object(Some(object_proto));
        let map_proto = self.heap.alloc_object(Some(object_proto));
        let set_proto = self.heap.alloc_object(Some(object_proto));
        let weak_map_proto = self.heap.alloc_object(Some(object_proto));
        let weak_set_proto = self.heap.alloc_object(Some(object_proto));
        let weak_ref_proto = self.heap.alloc_object(Some(object_proto));
        let finalization_registry_proto = self.heap.alloc_object(Some(object_proto));
        let array_buffer_proto = self.heap.alloc_object(Some(object_proto));
        let shared_array_buffer_proto = self.heap.alloc_object(Some(object_proto));
        let typed_array_proto = self.heap.alloc_object(Some(object_proto));
        let typed_array_protos =
            std::array::from_fn(|_| self.heap.alloc_object(Some(typed_array_proto)));
        let data_view_proto = self.heap.alloc_object(Some(object_proto));
        let error_proto = self.heap.alloc_object(Some(object_proto));
        let type_error_proto = self.heap.alloc_object(Some(error_proto));
        let reference_error_proto = self.heap.alloc_object(Some(error_proto));
        let syntax_error_proto = self.heap.alloc_object(Some(error_proto));
        let range_error_proto = self.heap.alloc_object(Some(error_proto));
        let uri_error_proto = self.heap.alloc_object(Some(error_proto));
        let eval_error_proto = self.heap.alloc_object(Some(error_proto));
        let aggregate_error_proto = self.heap.alloc_object(Some(error_proto));
        let global_object = self.heap.alloc_object(Some(object_proto));
        let realm_data = RealmData {
            id,
            object_proto,
            array_proto,
            string_proto,
            number_proto,
            boolean_proto,
            symbol_proto,
            bigint_proto,
            function_proto,
            generator_proto,
            async_iterator_proto,
            async_generator_proto,
            async_from_sync_iterator_proto,
            date_proto,
            promise_proto,
            regexp_proto,
            map_proto,
            set_proto,
            weak_map_proto,
            weak_set_proto,
            weak_ref_proto,
            finalization_registry_proto,
            array_buffer_proto,
            shared_array_buffer_proto,
            typed_array_proto,
            typed_array_protos,
            data_view_proto,
            error_proto,
            type_error_proto,
            reference_error_proto,
            syntax_error_proto,
            range_error_proto,
            uri_error_proto,
            eval_error_proto,
            aggregate_error_proto,
            global_object,
            global_lexicals: HashMap::new(),
            module_cache: HashMap::new(),
            module_records: HashMap::new(),
            cell_exports: HashMap::new(),
            promise_rejection_tracker: JsValue::UNDEFINED,
            promise_ctor: JsValue::UNDEFINED,
            destroyed: false,
        };
        if let Some(idx) = reuse_index {
            self.realms[idx] = realm_data;
        } else {
            self.realms.push(realm_data);
        }
        install_default_builtins(self, id);
        id
    }

    /// Returns true when `realm` exists and has not been destroyed.
    #[inline]
    pub fn is_realm_alive(&self, realm: RealmId) -> bool {
        self.realms
            .get(realm.0 as usize)
            .is_some_and(|data| !data.destroyed)
    }

    /// Destroys a non-default realm and releases its root set. Prototypes,
    /// globals, lexicals, module cache entries and the rejection tracker become
    /// collectible on the next GC; `RealmId` indices are never shifted and the
    /// slot may be reused by a later `create_realm()`.
    ///
    /// Returns `false` for the default realm (realm 0), unknown or already
    /// destroyed realms. Queued microtasks and scheduled host tasks belonging
    /// to the realm are removed; remaining hosts may still hold callbacks until
    /// their own cancellation hook runs.
    pub fn destroy_realm(&mut self, realm: RealmId) -> bool {
        if realm.0 == 0 {
            return false;
        }
        let Some(data) = self.realms.get_mut(realm.0 as usize) else {
            return false;
        };
        if data.destroyed {
            return false;
        }
        data.destroyed = true;
        data.global_lexicals.clear();
        data.module_cache.clear();
        data.module_records.clear();
        data.cell_exports.clear();
        data.promise_rejection_tracker = JsValue::UNDEFINED;
        data.promise_ctor = JsValue::UNDEFINED;
        self.microtasks.remove_realm(realm);
        let task_ids: Vec<u64> = self
            .scheduled_tasks
            .keys()
            .filter(|&&(task_realm, _)| task_realm == realm.0)
            .map(|&(_, id)| id)
            .collect();
        for id in task_ids {
            self.hooks.cancel_task(realm, id);
            self.scheduled_tasks.remove(&(realm.0, id));
        }
        true
    }

    pub fn next_random_u64(&mut self) -> u64 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        x
    }

    #[inline]
    pub fn default_realm(&self) -> RealmId {
        RealmId(0)
    }

    pub fn set_stress_gc(&mut self, enabled: bool) {
        self.heap.stress_gc = enabled;
    }

    pub fn set_max_heap_objects(&mut self, limit: Option<usize>) {
        self.heap.max_heap_objects = limit;
    }

    pub fn set_max_heap_bytes(&mut self, limit: Option<usize>) {
        self.heap.max_heap_bytes = limit;
    }

    pub fn set_max_call_stack_depth(&mut self, depth: usize) {
        self.max_call_stack_depth = depth;
    }

    pub fn set_promise_rejection_tracker(&mut self, realm: RealmId, callback: JsValue) {
        if !self.is_realm_alive(realm) {
            return;
        }
        self.realms[realm.0 as usize].promise_rejection_tracker = callback;
        self.heap.write_barrier(callback);
    }

    pub(crate) fn notify_promise_rejection(
        &mut self,
        promise: ObjectId,
        reason: JsValue,
        handled: bool,
    ) {
        if self.in_rejection_tracker {
            return;
        }
        let realm = promise_realm(self, promise);
        if !self.is_realm_alive(realm) {
            return;
        }
        let promise_val = JsValue::from_object(promise);
        self.in_rejection_tracker = true;
        let root = self.push_root(promise_val);
        self.push_root(reason);
        self.hooks
            .on_unhandled_rejection(realm, promise_val, reason, handled);
        let tracker = self.realms[realm.0 as usize].promise_rejection_tracker;
        if tracker.is_function() {
            let _ = self.call_value(
                realm,
                tracker,
                JsValue::UNDEFINED,
                &[promise_val, reason, JsValue::from_bool(handled)],
            );
        }
        self.pop_roots(root);
        self.in_rejection_tracker = false;
    }

    pub(crate) const MAP_ENTRY_HEAP_BYTES: usize = std::mem::size_of::<(JsValue, JsValue)>() + 32;
    pub(crate) const SET_ENTRY_HEAP_BYTES: usize = std::mem::size_of::<JsValue>() + 24;

    pub fn approx_heap_bytes(&self) -> usize {
        let mut total = 0usize;
        total = total.saturating_add(self.heap.objects.live_count().saturating_mul(64));
        total = total.saturating_add(self.heap.prop_slots.live_count().saturating_mul(96));
        total = total.saturating_add(self.heap.accessors.live_count().saturating_mul(32));
        total = total.saturating_add(self.heap.exotics.live_count().saturating_mul(64));
        total = total.saturating_add(self.heap.functions.live_count().saturating_mul(80));
        total = total.saturating_add(self.heap.upvalues.live_count().saturating_mul(24));
        total = total.saturating_add(self.heap.bigints.live_count().saturating_mul(48));
        total = total.saturating_add(self.heap.host_objects.live_count().saturating_mul(64));
        total = total.saturating_add(self.heap.async_frames.live_count().saturating_mul(256));
        total = total.saturating_add(
            self.heap
                .native_fns_live_count()
                .saturating_mul(std::mem::size_of::<crate::heap::NativeFunctionEntry>()),
        );
        total = total.saturating_add(self.heap.symbols_live_count().saturating_mul(24));
        for id in self.heap.buffers.iter_live_ids() {
            total = total.saturating_add(self.heap.buffers.get(id).len());
        }
        for id in self.heap.arrays.iter_live_ids() {
            total = total.saturating_add(
                self.heap
                    .arrays
                    .get(id)
                    .elements
                    .len()
                    .saturating_mul(std::mem::size_of::<JsValue>())
                    .saturating_add(32),
            );
        }
        for id in self.heap.strings.iter_live_ids() {
            let s = self.heap.strings.get(id);
            total = total.saturating_add(s.len_utf16().saturating_mul(2).saturating_add(24));
        }
        for id in self.heap.prop_slots.iter_live_ids() {
            total = total.saturating_add(
                self.heap
                    .prop_slots
                    .get(id)
                    .values
                    .len()
                    .saturating_mul(std::mem::size_of::<JsValue>()),
            );
        }
        for id in self.heap.bigints.iter_live_ids() {
            total = total.saturating_add(self.heap.bigints.get(id).heap_bytes());
        }
        for id in self.heap.exotics.iter_live_ids() {
            match self.heap.exotics.get(id) {
                ExoticData::Map(map) => {
                    total = total.saturating_add(
                        map.entries
                            .capacity()
                            .saturating_mul(Self::MAP_ENTRY_HEAP_BYTES),
                    );
                }
                ExoticData::Set(set) => {
                    total = total.saturating_add(
                        set.values
                            .capacity()
                            .saturating_mul(Self::SET_ENTRY_HEAP_BYTES),
                    );
                }
                _ => {}
            }
        }
        total = total.saturating_add(self.heap.protos.len().saturating_mul(128));
        total = total.saturating_add(self.heap.shapes.shape_count().saturating_mul(64));
        total
    }

    pub fn set_max_fuel(&mut self, max_fuel: u64) {
        self.max_fuel = max_fuel;
        self.fuel = max_fuel;
    }

    pub fn set_global(&mut self, realm: RealmId, name: AtomId, value: JsValue) {
        if !self.is_realm_alive(realm) {
            return;
        }
        let global_obj = self.realms[realm.0 as usize].global_object;
        self.heap.set_own_property_with_flags(
            global_obj,
            name.into(),
            value,
            PropertyFlags::BUILTIN_METHOD,
        );
    }

    pub fn get_global(&self, realm: RealmId, name: AtomId) -> JsValue {
        if !self.is_realm_alive(realm) {
            return JsValue::UNDEFINED;
        }
        if let Some(binding) = self.realms[realm.0 as usize].global_lexicals.get(&name) {
            return if binding.value.is_tdz() {
                JsValue::UNDEFINED
            } else {
                binding.value
            };
        }
        let global_obj = self.realms[realm.0 as usize].global_object;
        let value = self.heap.get_property_key(global_obj, name.into());
        if value.is_accessor() {
            JsValue::UNDEFINED
        } else {
            value
        }
    }

    pub fn delete_global_str(&mut self, realm: RealmId, name: &str) -> bool {
        if !self.is_realm_alive(realm) {
            return false;
        }
        let atom = self.atoms.intern(name);
        let global_obj = self.realms[realm.0 as usize].global_object;
        self.heap.delete_own_property(global_obj, atom.into())
    }

    pub fn format_stack_trace(&self, kind_name: &str, message: &str) -> String {
        let mut out = if message.is_empty() {
            kind_name.to_string()
        } else {
            format!("{kind_name}: {message}")
        };
        for frame in self.frames.iter().rev() {
            let fn_name = self.heap.protos[frame.proto_id as usize]
                .name
                .map(|a| self.atoms.get(a))
                .unwrap_or("<anonymous>");
            out.push_str("\n    at ");
            out.push_str(fn_name);
        }
        if self.frames.is_empty() {
            out.push_str("\n    at <script>");
        }
        out
    }

    pub fn has_pending_microtasks(&self) -> bool {
        !self.microtasks.is_empty()
    }

    /// Returns true when at least one queued microtask belongs to `realm`.
    pub fn has_pending_microtasks_for(&self, realm: RealmId) -> bool {
        self.microtasks.has_pending_for(realm)
    }

    /// Schedules a host task (macrotask) for `callback` in `realm`, delegating
    /// to `HostHooks::schedule_task`. The callback is rooted and traced by the
    /// runtime until it is cancelled or the realm is destroyed.
    pub fn schedule_task(&mut self, realm: RealmId, callback: JsValue) -> Result<u64, VmError> {
        if !self.is_realm_alive(realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        if !self.is_callable_value(callback) {
            return Err(VmError::TypeError("task callback must be callable".into()));
        }
        let root = self.push_root(callback);
        let result = self.hooks.schedule_task(realm, callback);
        self.pop_roots(root);
        let id = result?;
        self.heap.write_barrier(callback);
        self.scheduled_tasks.insert((realm.0, id), callback);
        Ok(id)
    }

    /// Cancels a previously scheduled host task via `HostHooks::cancel_task`
    /// and releases its runtime root when the host reports success.
    pub fn cancel_task(&mut self, realm: RealmId, id: u64) -> bool {
        if !self.is_realm_alive(realm) {
            return false;
        }
        let cancelled = self.hooks.cancel_task(realm, id);
        if cancelled {
            self.scheduled_tasks.remove(&(realm.0, id));
        }
        cancelled
    }

    pub fn alloc_array_buffer(&mut self, realm: RealmId, bytes: Vec<u8>) -> JsValue {
        let _ = self.gc_safepoint();
        let buf_id = self.heap.alloc_buffer(bytes);
        let proto = self
            .realms
            .get(realm.0 as usize)
            .filter(|r| !r.destroyed)
            .map(|r| r.array_buffer_proto);
        let obj = self
            .heap
            .alloc_object_with_exotic(proto, ExoticData::ArrayBuffer(buf_id));
        JsValue::from_object(obj)
    }

    pub fn read_buffer_bytes(&self, val: JsValue) -> Option<Vec<u8>> {
        let obj_id = val.as_object()?;
        let ex = self.heap.objects.get(obj_id.0).exotic;
        if ex == ObjectRecord::NO_EXOTIC {
            return None;
        }
        match self.heap.exotics.get(ex) {
            ExoticData::ArrayBuffer(bid) | ExoticData::SharedArrayBuffer(bid) => {
                Some(self.heap.buffers.get(bid.0).bytes.clone())
            }
            ExoticData::TypedArray(rec) => {
                let buf = self.heap.buffers.get(rec.buffer_id.0);
                if buf.detached {
                    return Some(Vec::new());
                }
                let byte_len = crate::builtins::typed_array::ta_effective_length(self, rec)
                    .saturating_mul(rec.kind.elem_size());
                let end = rec
                    .byte_offset
                    .saturating_add(byte_len)
                    .min(buf.bytes.len());
                let start = rec.byte_offset.min(end);
                Some(buf.bytes[start..end].to_vec())
            }
            ExoticData::DataView {
                buffer_id,
                byte_offset,
                byte_length,
                auto_length,
                ..
            } => {
                let buf = self.heap.buffers.get(buffer_id.0);
                if buf.detached {
                    return Some(Vec::new());
                }
                let len = if *auto_length {
                    buf.bytes.len().saturating_sub(*byte_offset)
                } else {
                    *byte_length
                };
                let end = byte_offset.saturating_add(len).min(buf.bytes.len());
                let start = (*byte_offset).min(end);
                Some(buf.bytes[start..end].to_vec())
            }
            _ => None,
        }
    }

    pub fn with_array_buffer_bytes_mut(&mut self, val: JsValue, f: impl FnOnce(&mut [u8])) -> bool {
        let Some(obj_id) = val.as_object() else {
            return false;
        };
        let ex = self.heap.objects.get(obj_id.0).exotic;
        if ex == ObjectRecord::NO_EXOTIC {
            return false;
        }
        let (bid, offset, len) = match self.heap.exotics.get(ex) {
            ExoticData::ArrayBuffer(bid) | ExoticData::SharedArrayBuffer(bid) => {
                (*bid, 0usize, None)
            }
            ExoticData::TypedArray(rec) => {
                let byte_len = crate::builtins::typed_array::ta_effective_length(self, rec)
                    .saturating_mul(rec.kind.elem_size());
                (rec.buffer_id, rec.byte_offset, Some(byte_len))
            }
            ExoticData::DataView {
                buffer_id,
                byte_offset,
                byte_length,
                auto_length,
                ..
            } => {
                let len = if *auto_length {
                    self.heap
                        .buffers
                        .get(buffer_id.0)
                        .bytes
                        .len()
                        .saturating_sub(*byte_offset)
                } else {
                    *byte_length
                };
                (*buffer_id, *byte_offset, Some(len))
            }
            _ => return false,
        };
        if self.heap.buffers.get(bid.0).detached {
            return false;
        }
        let buf = self.heap.buffers.get_mut(bid.0);
        let start = offset.min(buf.len());
        let end = match len {
            Some(l) => offset.saturating_add(l).min(buf.len()),
            None => buf.len(),
        };
        f(&mut buf[start..end]);
        true
    }

    pub fn alloc_array(&mut self, elements: Vec<JsValue>) -> JsValue {
        let _ = self.gc_safepoint();
        JsValue::from_array(self.heap.alloc_array(elements))
    }

    pub fn alloc_object(&mut self, realm: RealmId) -> ObjectId {
        let _ = self.gc_safepoint();
        let proto = self
            .realms
            .get(realm.0 as usize)
            .filter(|r| !r.destroyed)
            .map(|r| r.object_proto);
        self.heap.alloc_object(proto)
    }

    /// Number of live, GC-managed native function entries.
    #[inline]
    pub fn native_fn_count(&self) -> usize {
        self.heap.native_fns_live_count()
    }

    /// Number of live symbols (well-known, `Symbol.for` registry and reachable
    /// ordinary symbols).
    #[inline]
    pub fn live_symbol_count(&self) -> usize {
        self.heap.symbols_live_count()
    }

    pub fn get_object_prop_str(
        &mut self,
        realm: RealmId,
        obj: ObjectId,
        key: &str,
    ) -> Result<JsValue, VmError> {
        let atom = self.atoms.intern(key);
        self.get_object_prop_with_getter(realm, obj, atom.into())
    }

    pub fn set_object_prop_str(&mut self, _realm: RealmId, obj: ObjectId, key: &str, val: JsValue) {
        let atom = self.atoms.intern(key);
        self.heap.set_own_property(obj, atom, val);
    }

    /// Reads a JS string value as exact UTF-16 code units, preserving lone
    /// surrogates.
    pub fn read_string_units(&self, val: JsValue) -> Option<Vec<u16>> {
        crate::string::js_string_utf16(self, val)
    }

    /// Returns a UTF-8 display string for a JS string value. This is lossy for
    /// lone surrogates; use [`Runtime::read_string_units`] for exact access.
    pub fn read_string_value(&self, val: JsValue) -> Option<String> {
        self.read_string_units(val)
            .map(|units| String::from_utf16_lossy(&units))
    }

    /// Converts `val` to a JS string value using exact UTF-16 units whenever
    /// the conversion produces a string (including custom `toString` /
    /// `Symbol.toPrimitive` results).
    pub(crate) fn value_to_js_string(
        &mut self,
        realm: RealmId,
        val: JsValue,
    ) -> Result<JsValue, VmError> {
        if val.is_string() {
            return Ok(val);
        }
        if val.is_symbol() {
            return Err(VmError::TypeError(
                "Cannot convert a Symbol value to a string".into(),
            ));
        }
        if Self::is_object_like(val) {
            let prim = self.to_primitive(realm, val, "string")?;
            return self.value_to_js_string(realm, prim);
        }
        let s = self.format_value(val);
        Ok(self.alloc_string_value(&s))
    }

    pub(crate) fn value_to_js_string_units(
        &mut self,
        realm: RealmId,
        val: JsValue,
    ) -> Result<Vec<u16>, VmError> {
        let string_val = self.value_to_js_string(realm, val)?;
        Ok(crate::string::js_string_utf16(self, string_val).unwrap_or_default())
    }

    pub fn read_array_values(&self, val: JsValue) -> Option<Vec<JsValue>> {
        let arr_id = val.as_array()?;
        Some(self.heap.arrays.get(arr_id.0).elements.clone())
    }

    pub fn push_root(&mut self, value: JsValue) -> usize {
        let idx = self.roots.len();
        self.roots.push(value);
        idx
    }

    pub fn pop_roots(&mut self, saved_len: usize) {
        self.roots.truncate(saved_len);
    }

    pub fn alloc_host_object<T: HostObject>(&mut self, obj: T) -> JsValue {
        self.alloc_shared_host_object(Rc::new(RefCell::new(obj)))
    }

    pub fn alloc_shared_host_object<T: HostObject>(&mut self, obj: Rc<RefCell<T>>) -> JsValue {
        let _ = self.gc_safepoint();
        let dyn_obj: Rc<RefCell<dyn HostObject>> = obj;
        let id = self.heap.alloc_host_object(dyn_obj);
        JsValue::from_host_object(id)
    }

    pub fn with_host_object<T: HostObject, R>(
        &self,
        val: JsValue,
        f: impl FnOnce(&T) -> R,
    ) -> Option<R> {
        let host_id = val.as_host_object()?;
        let rc = self.heap.host_objects.get(host_id.0);
        let guard = rc.borrow();
        let any_ref: &dyn Any = &*guard;
        any_ref.downcast_ref::<T>().map(f)
    }

    pub fn with_host_object_mut<T: HostObject, R>(
        &mut self,
        val: JsValue,
        f: impl FnOnce(&mut T) -> R,
    ) -> Option<R> {
        let host_id = val.as_host_object()?;
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        let mut guard = rc.borrow_mut();
        let any_mut: &mut dyn Any = &mut *guard;
        any_mut.downcast_mut::<T>().map(f)
    }

    #[inline]
    pub fn intern(&mut self, s: &str) -> AtomId {
        self.atoms.intern(s)
    }

    pub fn set_global_str(&mut self, realm: RealmId, name: &str, value: JsValue) {
        let atom = self.atoms.intern(name);
        self.set_global(realm, atom, value);
    }

    pub fn get_global_str(&mut self, realm: RealmId, name: &str) -> JsValue {
        let atom = self.atoms.intern(name);
        self.get_global(realm, atom)
    }

    pub fn define_global_fn(
        &mut self,
        realm: RealmId,
        name: &str,
        func: crate::heap::NativeFn,
    ) -> JsValue {
        let atom = self.atoms.intern(name);
        let nf = self.heap.register_native_fn(atom, func);
        let val = JsValue::from_native_fn(nf);
        self.set_global(realm, atom, val);
        val
    }

    pub fn define_method(&mut self, obj: ObjectId, name: &str, func: crate::heap::NativeFn) {
        crate::builtins::define_method(self, obj, name, func);
    }

    pub fn define_accessor_fns(
        &mut self,
        obj: ObjectId,
        name: &str,
        getter: Option<crate::heap::NativeFn>,
        setter: Option<crate::heap::NativeFn>,
    ) {
        let atom = self.atoms.intern(name);
        let g = getter.map(|f| JsValue::from_native_fn(self.heap.register_native_fn(atom, f)));
        let s = setter.map(|f| JsValue::from_native_fn(self.heap.register_native_fn(atom, f)));
        self.heap.define_accessor(obj, atom.into(), g, s);
    }

    #[inline]
    pub fn write_barrier(&mut self, val: JsValue) {
        self.heap.write_barrier(val);
    }

    pub fn alloc_string_value(&mut self, s: &str) -> JsValue {
        if let Some(inline) = JsValue::try_from_inline_ascii(s) {
            return inline;
        }
        let _ = self.gc_safepoint();
        let id = self.heap.alloc_string(JsHeapString::from_utf8(s));
        JsValue::from_heap_str(id)
    }

    pub fn alloc_bigint_value(&mut self, b: JsBigInt) -> JsValue {
        let _ = self.gc_safepoint();
        let id = self.heap.alloc_bigint(b);
        JsValue::from_bigint(id)
    }

    pub fn alloc_promise_guard(&mut self, realm: RealmId) -> ObjectId {
        let proto = self.realms[realm.0 as usize].object_proto;
        let guard = self.heap.alloc_object(Some(proto));
        self.heap
            .set_own_property(guard, AtomId::VALUE, JsValue::FALSE);
        guard
    }

    pub fn alloc_promise_settler_guarded(
        &mut self,
        promise: ObjectId,
        is_reject: bool,
        guard: ObjectId,
    ) -> JsValue {
        let id = self.heap.register_native_kind_with_length(
            AtomId::EMPTY,
            NativeKind::PromiseSettler {
                promise,
                is_reject,
                guard,
            },
            1,
        );
        JsValue::from_native_fn(id)
    }

    pub fn alloc_promise_settler_pair(
        &mut self,
        realm: RealmId,
        promise: ObjectId,
    ) -> (JsValue, JsValue) {
        let guard = self.alloc_promise_guard(realm);
        let root = self.push_root(JsValue::from_object(guard));
        let resolve_fn = self.alloc_promise_settler_guarded(promise, false, guard);
        self.push_root(resolve_fn);
        let reject_fn = self.alloc_promise_settler_guarded(promise, true, guard);
        self.pop_roots(root);
        (resolve_fn, reject_fn)
    }

    pub fn alloc_promise_all_step(
        &mut self,
        realm: RealmId,
        results: ArrayId,
        remaining: ObjectId,
        resolve: JsValue,
        index: usize,
    ) -> JsValue {
        let guard = self.alloc_promise_guard(realm);
        let id = self.heap.register_native_kind_with_length(
            AtomId::EMPTY,
            NativeKind::PromiseAllStep {
                results,
                remaining,
                resolve,
                index,
                guard,
            },
            1,
        );
        JsValue::from_native_fn(id)
    }

    pub fn alloc_promise_all_settled_step(
        &mut self,
        realm: RealmId,
        results: ArrayId,
        remaining: ObjectId,
        resolve: JsValue,
        index: usize,
        is_reject: bool,
    ) -> JsValue {
        let guard = self.alloc_promise_guard(realm);
        let id = self.heap.register_native_kind_with_length(
            AtomId::EMPTY,
            NativeKind::PromiseAllSettledStep {
                results,
                remaining,
                resolve,
                index,
                is_reject,
                guard,
            },
            1,
        );
        JsValue::from_native_fn(id)
    }

    pub fn alloc_promise_any_reject_step(
        &mut self,
        realm: RealmId,
        errors: ArrayId,
        remaining: ObjectId,
        index: usize,
        reject: JsValue,
    ) -> JsValue {
        let guard = self.alloc_promise_guard(realm);
        let id = self.heap.register_native_kind_with_length(
            AtomId::EMPTY,
            NativeKind::PromiseAnyRejectStep {
                errors,
                remaining,
                index,
                reject,
                guard,
            },
            1,
        );
        JsValue::from_native_fn(id)
    }

    pub fn alloc_promise_finally_value(&mut self, value: JsValue, is_reject: bool) -> JsValue {
        let id = self.heap.register_native_kind(
            AtomId::FINALLY,
            NativeKind::PromiseFinallyValue { value, is_reject },
        );
        JsValue::from_native_fn(id)
    }

    pub fn enqueue_microtask(&mut self, realm: RealmId, job: JsValue) {
        self.heap.write_barrier(job);
        self.microtasks.enqueue(realm, job);
    }

    pub fn enqueue_promise_thenable(
        &mut self,
        promise: ObjectId,
        thenable: JsValue,
        then_fn: JsValue,
    ) {
        let realm = promise_realm(self, promise);
        self.heap.write_barrier(JsValue::from_object(promise));
        self.heap.write_barrier(thenable);
        self.heap.write_barrier(then_fn);
        self.microtasks.enqueue_job(
            realm,
            MicrotaskJob::PromiseThenable {
                promise,
                thenable,
                then_fn,
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn enqueue_microtask_reaction(
        &mut self,
        realm: RealmId,
        on_fulfill: JsValue,
        on_reject: JsValue,
        target: Option<ObjectId>,
        cap_resolve: JsValue,
        cap_reject: JsValue,
        settled_val: JsValue,
        is_reject: bool,
    ) {
        self.heap.write_barrier(on_fulfill);
        self.heap.write_barrier(on_reject);
        self.heap.write_barrier(cap_resolve);
        self.heap.write_barrier(cap_reject);
        if let Some(target) = target {
            self.heap.write_barrier(JsValue::from_object(target));
        }
        self.heap.write_barrier(settled_val);
        self.microtasks.enqueue_job(
            realm,
            MicrotaskJob::PromiseReaction {
                on_fulfill,
                on_reject,
                target,
                cap_resolve,
                cap_reject,
                settled_val,
                is_reject,
            },
        );
    }

    pub fn enqueue_async_resume(
        &mut self,
        realm: RealmId,
        frame_id: AsyncFrameId,
        settled_val: JsValue,
        is_reject: bool,
    ) {
        self.heap.write_barrier(settled_val);
        self.microtasks.enqueue_job(
            realm,
            MicrotaskJob::ResumeAsync {
                frame_id,
                settled_val,
                is_reject,
            },
        );
    }

    pub fn drain_microtasks(&mut self, realm: RealmId) -> Result<usize, VmError> {
        if !self.is_realm_alive(realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        if self.frames.is_empty() {
            self.fuel = self.max_fuel;
        }
        let mut count = 0usize;
        loop {
            if !self.microtasks.has_pending_for(realm) {
                break;
            }
            self.tick_work()?;
            let Some(queued) = self.microtasks.pop_for_realm(realm) else {
                break;
            };
            if queued.realm != realm || !self.is_realm_alive(queued.realm) {
                continue;
            }
            let job_realm = queued.realm;
            match queued.job {
                MicrotaskJob::Call(cb) => {
                    let root_mark = self.push_root(cb);
                    let res = self.call_value(job_realm, cb, JsValue::UNDEFINED, &[]);
                    self.pop_roots(root_mark);
                    res?;
                }
                MicrotaskJob::PromiseReaction {
                    on_fulfill,
                    on_reject,
                    target,
                    cap_resolve,
                    cap_reject,
                    settled_val,
                    is_reject,
                } => {
                    self.run_promise_reaction_job(
                        job_realm,
                        on_fulfill,
                        on_reject,
                        target,
                        cap_resolve,
                        cap_reject,
                        settled_val,
                        is_reject,
                    )?;
                }
                MicrotaskJob::PromiseThenable {
                    promise,
                    thenable,
                    then_fn,
                } => {
                    self.run_promise_thenable_job(promise, thenable, then_fn)?;
                }
                MicrotaskJob::ResumeAsync {
                    frame_id,
                    settled_val,
                    is_reject,
                } => {
                    let root = self.push_root(settled_val);
                    let res = self.resume_async_frame(frame_id, settled_val, is_reject);
                    self.pop_roots(root);
                    res?;
                }
                MicrotaskJob::FinalizationRegistryCleanup {
                    callback,
                    held_value,
                } => {
                    let root = self.push_root(callback);
                    self.push_root(held_value);
                    let res =
                        self.call_value(job_realm, callback, JsValue::UNDEFINED, &[held_value]);
                    self.pop_roots(root);
                    res?;
                }
            }
            count += 1;
        }
        Ok(count)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_promise_reaction_job(
        &mut self,
        realm: RealmId,
        on_fulfill: JsValue,
        on_reject: JsValue,
        target: Option<ObjectId>,
        cap_resolve: JsValue,
        cap_reject: JsValue,
        settled_val: JsValue,
        is_reject: bool,
    ) -> Result<(), VmError> {
        let handler = if is_reject { on_reject } else { on_fulfill };
        let has_cap = !cap_resolve.is_undefined() || !cap_reject.is_undefined();
        let root_mark = self.push_root(settled_val);
        self.push_root(handler);
        if has_cap {
            self.push_root(cap_resolve);
            self.push_root(cap_reject);
        }
        if let Some(t) = target {
            self.push_root(JsValue::from_object(t));
        }
        let settle_ok = |rt: &mut Runtime, value: JsValue| -> Result<(), VmError> {
            if has_cap {
                let value_root = rt.push_root(value);
                let outcome = rt.call_value(realm, cap_resolve, JsValue::UNDEFINED, &[value]);
                rt.pop_roots(value_root);
                outcome.map(|_| ())
            } else if let Some(t) = target {
                let value_root = rt.push_root(value);
                let outcome = resolve_promise(rt, t, value);
                rt.pop_roots(value_root);
                outcome
            } else {
                Ok(())
            }
        };
        let settle_reject = |rt: &mut Runtime, reason: JsValue| -> Result<(), VmError> {
            if has_cap {
                let reason_root = rt.push_root(reason);
                let outcome = rt.call_value(realm, cap_reject, JsValue::UNDEFINED, &[reason]);
                rt.pop_roots(reason_root);
                outcome.map(|_| ())
            } else {
                if let Some(t) = target {
                    reject_promise(rt, t, reason);
                }
                Ok(())
            }
        };
        let result = (|| -> Result<(), VmError> {
            if self.is_callable_value(handler) {
                match self.call_value(realm, handler, JsValue::UNDEFINED, &[settled_val]) {
                    Ok(ret) => settle_ok(self, ret)?,
                    Err(err) => {
                        let reason = self.vm_error_to_thrown(realm, err)?;
                        settle_reject(self, reason)?;
                    }
                }
            } else if is_reject {
                settle_reject(self, settled_val)?;
            } else {
                settle_ok(self, settled_val)?;
            }
            Ok(())
        })();
        self.pop_roots(root_mark);
        result
    }

    fn run_promise_thenable_job(
        &mut self,
        promise: ObjectId,
        thenable: JsValue,
        then_fn: JsValue,
    ) -> Result<(), VmError> {
        let realm = promise_realm(self, promise);
        let root_mark = self.push_root(JsValue::from_object(promise));
        self.push_root(thenable);
        self.push_root(then_fn);
        let (resolve_fn, reject_fn) = self.alloc_promise_settler_pair(realm, promise);
        self.push_root(resolve_fn);
        self.push_root(reject_fn);
        let result = match self.call_value(realm, then_fn, thenable, &[resolve_fn, reject_fn]) {
            Ok(_) => Ok(()),
            Err(err) => match self.vm_error_to_thrown_public(realm, err) {
                Ok(reason) => {
                    let reason_root = self.push_root(reason);
                    let call = self.call_value(realm, reject_fn, JsValue::UNDEFINED, &[reason]);
                    self.pop_roots(reason_root);
                    call.map(|_| ())
                }
                Err(uncatchable) => Err(uncatchable),
            },
        };
        self.pop_roots(root_mark);
        result
    }

    fn generator_is_async(&self, gen_id: ObjectId) -> bool {
        if !self.heap.objects.is_live(gen_id.0) {
            return false;
        }
        let ex = self.heap.objects.get(gen_id.0).exotic;
        if ex == ObjectRecord::NO_EXOTIC {
            return false;
        }
        matches!(
            self.heap.exotics.get(ex),
            ExoticData::Generator(gen) if gen.is_async
        )
    }

    fn make_return_completion(&mut self, value: JsValue) -> JsValue {
        let id = self
            .heap
            .register_native_kind(AtomId::EMPTY, NativeKind::ReturnCompletion { value });
        JsValue::from_native_fn(id)
    }

    fn return_completion_value(&self, value: JsValue) -> Option<JsValue> {
        let nf_id = value.as_native_fn()?;
        let entry = self.heap.native_fn(nf_id)?;
        match entry.kind {
            NativeKind::ReturnCompletion { value } => Some(value),
            _ => None,
        }
    }

    pub fn resume_generator(
        &mut self,
        realm: RealmId,
        gen_id: ObjectId,
        mode: ResumeMode,
    ) -> Result<JsValue, VmError> {
        if !self.is_realm_alive(realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        let ex = self.heap.objects.get(gen_id.0).exotic;
        let (status, snap) = match self.heap.exotics.get_mut(ex) {
            ExoticData::Generator(gen_state) => {
                let st = gen_state.status;
                if gen_state.is_async {
                    return Err(VmError::TypeError(
                        "not a synchronous Generator object".into(),
                    ));
                }
                if st == GeneratorStatus::Executing {
                    return Err(VmError::TypeError("Generator is already executing".into()));
                }
                match mode {
                    ResumeMode::Return(val) if st != GeneratorStatus::SuspendedYield => {
                        gen_state.status = GeneratorStatus::Completed;
                        gen_state.regs.clear();
                        gen_state.upvalues.clear();
                        gen_state.raw_args.clear();
                        gen_state.suspended_upvalues.clear();
                        return Ok(make_iter_result(self, realm, val, true));
                    }
                    ResumeMode::Throw(err) if st != GeneratorStatus::SuspendedYield => {
                        gen_state.status = GeneratorStatus::Completed;
                        gen_state.regs.clear();
                        gen_state.upvalues.clear();
                        gen_state.raw_args.clear();
                        gen_state.suspended_upvalues.clear();
                        return Err(VmError::Throw(err));
                    }
                    ResumeMode::Next(_) if st == GeneratorStatus::Completed => {
                        return Ok(make_iter_result(self, realm, JsValue::UNDEFINED, true));
                    }
                    _ => {
                        gen_state.status = GeneratorStatus::Executing;
                        let cloned = gen_state.clone();
                        (st, cloned)
                    }
                }
            }
            _ => return Err(VmError::TypeError("not a Generator object".into())),
        };

        if self.frames.len() >= self.max_call_stack_depth {
            if let ExoticData::Generator(gs) = self.heap.exotics.get_mut(ex) {
                gs.status = status;
            }
            return Err(VmError::RangeError(
                "Maximum call stack size exceeded".into(),
            ));
        }
        let max_regs = snap.regs.len();
        let reg_base = self.regs.len();
        self.regs.extend_from_slice(&snap.regs);
        self.restore_upvalues(reg_base, &snap.suspended_upvalues);
        let base_depth = self.frames.len();
        self.frames.push(CallFrame {
            proto_id: snap.proto_id,
            func_val: snap.func_val,
            realm: snap.realm,
            pc: snap.pc,
            reg_base,
            max_regs,
            ret_reg: 0,
            this_val: snap.this_val,
            new_target: JsValue::UNDEFINED,
            upvalues: snap.upvalues,
            raw_args: snap.raw_args,
            async_promise: None,
            active_generator: Some(gen_id),
            is_top: true,
            is_construct: false,
            is_super_construct: false,
            module_ns: None,
            module_entry_initial: false,
            this_cell: None,
            super_init_cell: None,
            super_bind_throws: false,
            this_placeholder_cell: None,
        });

        let root_mark = self.push_root(JsValue::from_object(gen_id));
        if status == GeneratorStatus::SuspendedYield {
            match mode {
                ResumeMode::Next(val) => {
                    self.regs[reg_base + snap.resume_reg] = val;
                    if let Some(mode_reg) = snap.resume_mode_reg {
                        self.regs[reg_base + mode_reg] = JsValue::from_int32(0);
                    }
                }
                ResumeMode::Throw(err) => {
                    if let Some(mode_reg) = snap.resume_mode_reg {
                        self.regs[reg_base + snap.resume_reg] = err;
                        self.regs[reg_base + mode_reg] = JsValue::from_int32(1);
                    } else if let Err(unhandled) =
                        self.handle_exception(base_depth, snap.realm, VmError::Throw(err))
                    {
                        set_generator_completed(self, gen_id);
                        self.pop_roots(root_mark);
                        return Err(unhandled);
                    }
                    if self.frames.len() <= base_depth {
                        set_generator_completed(self, gen_id);
                        self.pop_roots(root_mark);
                        return Ok(make_iter_result(self, realm, JsValue::UNDEFINED, true));
                    }
                }
                ResumeMode::Return(val) => {
                    if let Some(mode_reg) = snap.resume_mode_reg {
                        self.regs[reg_base + snap.resume_reg] = val;
                        self.regs[reg_base + mode_reg] = JsValue::from_int32(2);
                    } else {
                        let marker = self.make_return_completion(val);
                        let marker_root = self.push_root(marker);
                        let outcome =
                            self.handle_exception(base_depth, snap.realm, VmError::Throw(marker));
                        self.pop_roots(marker_root);
                        if let Err(unhandled) = outcome {
                            self.pending_generator_return = None;
                            set_generator_completed(self, gen_id);
                            self.pop_roots(root_mark);
                            return Err(unhandled);
                        }
                        if self.frames.len() <= base_depth {
                            let value = self
                                .pending_generator_return
                                .take()
                                .unwrap_or(JsValue::UNDEFINED);
                            self.pop_roots(root_mark);
                            return Ok(make_iter_result(self, realm, value, true));
                        }
                    }
                }
            }
        } else if matches!(mode, ResumeMode::Throw(_)) {
            if let ResumeMode::Throw(err) = mode {
                if let Err(unhandled) =
                    self.handle_exception(base_depth, snap.realm, VmError::Throw(err))
                {
                    set_generator_completed(self, gen_id);
                    self.pop_roots(root_mark);
                    return Err(unhandled);
                }
                if self.frames.len() <= base_depth {
                    set_generator_completed(self, gen_id);
                    self.pop_roots(root_mark);
                    return Ok(make_iter_result(self, realm, JsValue::UNDEFINED, true));
                }
            }
        }

        let res = self.run_loop(base_depth);
        self.pop_roots(root_mark);
        match res {
            Ok(mut val) => {
                if let Some(returned) = self.pending_generator_return.take() {
                    val = returned;
                }
                let done = match self
                    .heap
                    .exotics
                    .get(self.heap.objects.get(gen_id.0).exotic)
                {
                    ExoticData::Generator(gs) => gs.status == GeneratorStatus::Completed,
                    _ => true,
                };
                Ok(make_iter_result(self, realm, val, done))
            }
            Err(err) => {
                set_generator_completed(self, gen_id);
                self.close_upvalues_from(reg_base);
                self.regs.truncate(reg_base);
                while self.frames.len() > base_depth {
                    self.frames.pop();
                }
                Err(err)
            }
        }
    }

    /// Enqueue one async generator request (`next`/`return`/`throw`) and pump
    /// the queue. Each request gets its own promise; concurrent requests are
    /// queued FIFO (unlike sync generators, which reject re-entrant calls).
    pub fn async_generator_enqueue(
        &mut self,
        realm: RealmId,
        gen_id: ObjectId,
        mode: ResumeMode,
        arg: JsValue,
    ) -> Result<JsValue, VmError> {
        if !self.is_realm_alive(realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        let root_mark = self.push_root(JsValue::from_object(gen_id));
        self.push_root(arg);
        let result = (|| -> Result<JsValue, VmError> {
            let gen_realm = if self.generator_is_async(gen_id) {
                let ex = self.heap.objects.get(gen_id.0).exotic;
                match self.heap.exotics.get(ex) {
                    ExoticData::Generator(gen) => gen.realm,
                    _ => unreachable!(),
                }
            } else {
                return Err(VmError::TypeError(
                    "Method called on non-AsyncGenerator object".into(),
                ));
            };
            if !self.is_realm_alive(gen_realm) {
                return Err(VmError::RuntimeError("realm has been destroyed".into()));
            }
            let promise = alloc_promise(self, gen_realm);
            let promise_val = JsValue::from_object(promise);
            self.push_root(promise_val);
            self.heap.write_barrier(promise_val);
            self.heap.write_barrier(arg);
            let ex = self.heap.objects.get(gen_id.0).exotic;
            if let ExoticData::Generator(gen) = self.heap.exotics.get_mut(ex) {
                gen.requests
                    .push_back(AsyncGeneratorRequest { promise, mode, arg });
            }
            match self.async_generator_pump(gen_id) {
                Ok(()) => Ok(promise_val),
                Err(err) => {
                    // Drop our request if it was never picked up (for example a
                    // call-depth or fuel checkpoint before starting), so a later
                    // retry does not leave an orphaned promise in the queue.
                    let ex = self.heap.objects.get(gen_id.0).exotic;
                    if ex != ObjectRecord::NO_EXOTIC {
                        if let ExoticData::Generator(gen) = self.heap.exotics.get_mut(ex) {
                            if gen.current_request != Some(promise)
                                && gen.requests.back().is_some_and(|r| r.promise == promise)
                            {
                                gen.requests.pop_back();
                            }
                        }
                    }
                    Err(err)
                }
            }
        })();
        self.pop_roots(root_mark);
        result
    }

    fn settle_async_generator_completed_request(
        &mut self,
        gen_id: ObjectId,
        req: AsyncGeneratorRequest,
    ) -> Result<(), VmError> {
        let root_mark = self.push_root(JsValue::from_object(gen_id));
        self.push_root(JsValue::from_object(req.promise));
        self.push_root(req.arg);
        let realm = {
            let ex = self.heap.objects.get(gen_id.0).exotic;
            if ex == ObjectRecord::NO_EXOTIC {
                self.pop_roots(root_mark);
                return Ok(());
            }
            match self.heap.exotics.get(ex) {
                ExoticData::Generator(gen) => gen.realm,
                _ => {
                    self.pop_roots(root_mark);
                    return Ok(());
                }
            }
        };
        let outcome = match req.mode {
            ResumeMode::Next(_) => {
                let result = make_iter_result(self, realm, JsValue::UNDEFINED, true);
                self.push_root(result);
                resolve_promise(self, req.promise, result)
            }
            ResumeMode::Return(value) => {
                let result = make_iter_result(self, realm, value, true);
                self.push_root(result);
                resolve_promise(self, req.promise, result)
            }
            ResumeMode::Throw(err) => {
                reject_promise(self, req.promise, err);
                Ok(())
            }
        };
        self.pop_roots(root_mark);
        outcome
    }

    fn complete_async_generator_with_value(
        &mut self,
        gen_id: ObjectId,
        value: JsValue,
    ) -> Result<(), VmError> {
        let root_mark = self.push_root(JsValue::from_object(gen_id));
        self.push_root(value);
        let outcome = (|| -> Result<(), VmError> {
            if !self.heap.objects.is_live(gen_id.0) {
                return Ok(());
            }
            let ex = self.heap.objects.get(gen_id.0).exotic;
            if ex == ObjectRecord::NO_EXOTIC {
                return Ok(());
            }
            let (realm, request) = match self.heap.exotics.get_mut(ex) {
                ExoticData::Generator(gen) => {
                    gen.status = GeneratorStatus::Completed;
                    gen.regs.clear();
                    gen.upvalues.clear();
                    gen.raw_args.clear();
                    gen.suspended_upvalues.clear();
                    (gen.realm, gen.current_request.take())
                }
                _ => return Ok(()),
            };
            if let Some(promise) = request {
                self.push_root(JsValue::from_object(promise));
                let result = make_iter_result(self, realm, value, true);
                self.push_root(result);
                resolve_promise(self, promise, result)?;
            }
            Ok(())
        })();
        self.pop_roots(root_mark);
        outcome
    }

    fn complete_async_generator_with_reject(&mut self, gen_id: ObjectId, reason: JsValue) {
        let root_mark = self.push_root(JsValue::from_object(gen_id));
        self.push_root(reason);
        if self.heap.objects.is_live(gen_id.0) {
            let ex = self.heap.objects.get(gen_id.0).exotic;
            if ex != ObjectRecord::NO_EXOTIC {
                let request = match self.heap.exotics.get_mut(ex) {
                    ExoticData::Generator(gen) => {
                        gen.status = GeneratorStatus::Completed;
                        gen.regs.clear();
                        gen.upvalues.clear();
                        gen.raw_args.clear();
                        gen.suspended_upvalues.clear();
                        gen.current_request.take()
                    }
                    _ => None,
                };
                if let Some(promise) = request {
                    self.push_root(JsValue::from_object(promise));
                    reject_promise(self, promise, reason);
                }
            }
        }
        self.pop_roots(root_mark);
    }

    fn resume_async_generator_request(
        &mut self,
        gen_id: ObjectId,
        status: GeneratorStatus,
        mode: ResumeMode,
    ) -> Result<(), VmError> {
        let (
            proto_id,
            func_val,
            realm,
            pc,
            resume_reg,
            resume_mode_reg,
            mut regs,
            this_val,
            upvalues,
            raw_args,
            suspended_upvalues,
        ) = {
            let ex = self.heap.objects.get(gen_id.0).exotic;
            let ExoticData::Generator(gen) = self.heap.exotics.get(ex) else {
                return Ok(());
            };
            (
                gen.proto_id,
                gen.func_val,
                gen.realm,
                gen.pc,
                gen.resume_reg,
                gen.resume_mode_reg,
                gen.regs.clone(),
                gen.this_val,
                gen.upvalues.clone(),
                gen.raw_args.clone(),
                gen.suspended_upvalues.clone(),
            )
        };
        let frame_pc = pc;
        let mut throw_via_exception = false;
        if status == GeneratorStatus::SuspendedYield {
            match mode {
                ResumeMode::Next(arg) => {
                    if resume_reg < regs.len() {
                        regs[resume_reg] = arg;
                        self.heap.write_barrier(arg);
                    }
                    if let Some(mode_reg) = resume_mode_reg {
                        if mode_reg < regs.len() {
                            regs[mode_reg] = JsValue::from_int32(0);
                        }
                    }
                }
                ResumeMode::Throw(err) if resume_mode_reg.is_some() => {
                    if resume_reg < regs.len() {
                        regs[resume_reg] = err;
                        self.heap.write_barrier(err);
                    }
                    if let Some(mode_reg) = resume_mode_reg {
                        if mode_reg < regs.len() {
                            regs[mode_reg] = JsValue::from_int32(1);
                        }
                    }
                }
                ResumeMode::Throw(_) => {
                    throw_via_exception = true;
                }
                ResumeMode::Return(_) => {}
            }
        }
        let max_regs = regs.len();
        let reg_base = self.regs.len();
        let base_depth = self.frames.len();
        self.regs.extend_from_slice(&regs);
        self.restore_upvalues(reg_base, &suspended_upvalues);
        self.frames.push(CallFrame {
            proto_id,
            func_val,
            realm,
            pc: frame_pc,
            reg_base,
            max_regs,
            ret_reg: 0,
            this_val,
            new_target: JsValue::UNDEFINED,
            upvalues,
            raw_args,
            async_promise: None,
            active_generator: Some(gen_id),
            is_top: true,
            is_construct: false,
            is_super_construct: false,
            module_ns: None,
            module_entry_initial: false,
            this_cell: None,
            super_init_cell: None,
            super_bind_throws: false,
            this_placeholder_cell: None,
        });
        let gen_root = self.push_root(JsValue::from_object(gen_id));
        let outcome = (|| -> Result<(), VmError> {
            if throw_via_exception {
                if let ResumeMode::Throw(err) = mode {
                    if let Err(unhandled) =
                        self.handle_exception(base_depth, realm, VmError::Throw(err))
                    {
                        match unhandled {
                            VmError::Interrupted | VmError::OutOfMemory => return Err(unhandled),
                            other => {
                                let reason = self.vm_error_to_thrown(realm, other)?;
                                self.complete_async_generator_with_reject(gen_id, reason);
                                return Ok(());
                            }
                        }
                    }
                    if self.frames.len() <= base_depth {
                        return Ok(());
                    }
                }
            }
            match self.run_loop(base_depth) {
                Ok(_) => Ok(()),
                Err(err @ (VmError::Interrupted | VmError::OutOfMemory)) => {
                    self.close_upvalues_from(reg_base);
                    self.regs.truncate(reg_base);
                    while self.frames.len() > base_depth {
                        self.frames.pop();
                    }
                    Err(err)
                }
                Err(err) => {
                    self.close_upvalues_from(reg_base);
                    self.regs.truncate(reg_base);
                    while self.frames.len() > base_depth {
                        self.frames.pop();
                    }
                    let still_executing = {
                        let ex = self.heap.objects.get(gen_id.0).exotic;
                        ex != ObjectRecord::NO_EXOTIC
                            && matches!(
                                self.heap.exotics.get(ex),
                                ExoticData::Generator(gen)
                                    if gen.status == GeneratorStatus::Executing
                            )
                    };
                    if still_executing {
                        let reason = self.vm_error_to_thrown(realm, err)?;
                        self.complete_async_generator_with_reject(gen_id, reason);
                    }
                    Ok(())
                }
            }
        })();
        self.pop_roots(gen_root);
        outcome
    }

    fn start_async_generator_return(
        &mut self,
        gen_id: ObjectId,
        value: JsValue,
    ) -> Result<(), VmError> {
        let (
            proto_id,
            func_val,
            realm,
            pc,
            resume_reg,
            resume_mode_reg,
            regs,
            this_val,
            upvalues,
            raw_args,
            suspended_upvalues,
        ) = {
            let ex = self.heap.objects.get(gen_id.0).exotic;
            let ExoticData::Generator(gen) = self.heap.exotics.get(ex) else {
                return Ok(());
            };
            (
                gen.proto_id,
                gen.func_val,
                gen.realm,
                gen.pc,
                gen.resume_reg,
                gen.resume_mode_reg,
                gen.regs.clone(),
                gen.this_val,
                gen.upvalues.clone(),
                gen.raw_args.clone(),
                gen.suspended_upvalues.clone(),
            )
        };
        let target_p = match promise_resolve_value(self, realm, value) {
            Ok(p) => p,
            Err(err @ (VmError::Interrupted | VmError::OutOfMemory)) => return Err(err),
            Err(err) => {
                let reason = self.vm_error_to_thrown(realm, err)?;
                self.complete_async_generator_with_reject(gen_id, reason);
                return Ok(());
            }
        };
        let root_mark = self.push_root(JsValue::from_object(target_p));
        let frame_id = self.heap.alloc_async_frame(SuspendedAsyncFrame {
            proto_id,
            func_val,
            realm,
            pc,
            resume_reg,
            resume_mode_reg,
            regs,
            this_val,
            new_target: JsValue::UNDEFINED,
            this_cell: None,
            super_init_cell: None,
            this_placeholder_cell: None,
            upvalues,
            raw_args,
            promise: None,
            module_ns: None,
            generator_id: Some(gen_id),
            kind: SuspendedAsyncKind::Return,
            suspended_upvalues,
        });
        attach_reaction(self, target_p, PromiseReaction::ResumeAsync { frame_id });
        self.pop_roots(root_mark);
        Ok(())
    }

    fn async_generator_pump(&mut self, gen_id: ObjectId) -> Result<(), VmError> {
        let root_mark = self.push_root(JsValue::from_object(gen_id));
        let result = (|| -> Result<(), VmError> {
            loop {
                if !self.heap.objects.is_live(gen_id.0) {
                    break;
                }
                let ex = self.heap.objects.get(gen_id.0).exotic;
                if ex == ObjectRecord::NO_EXOTIC {
                    break;
                }
                let (status, has_current, front_kind) = {
                    let ExoticData::Generator(gen) = self.heap.exotics.get(ex) else {
                        break;
                    };
                    if !gen.is_async {
                        break;
                    }
                    let front = gen.requests.front().map(|req| match req.mode {
                        ResumeMode::Next(_) => 0u8,
                        ResumeMode::Return(_) => 1u8,
                        ResumeMode::Throw(_) => 2u8,
                    });
                    (gen.status, gen.current_request.is_some(), front)
                };
                if status == GeneratorStatus::Completed {
                    if has_current || front_kind.is_none() {
                        break;
                    }
                    self.tick_work()?;
                    let req = {
                        let ExoticData::Generator(gen) = self.heap.exotics.get_mut(ex) else {
                            break;
                        };
                        gen.requests.pop_front()
                    };
                    let Some(req) = req else { break };
                    self.settle_async_generator_completed_request(gen_id, req)?;
                    continue;
                }
                if has_current || front_kind.is_none() {
                    break;
                }
                if status == GeneratorStatus::Executing {
                    break;
                }
                let can_settle_without_run = match front_kind {
                    Some(1) => true,
                    Some(2) => status == GeneratorStatus::SuspendedStart,
                    _ => false,
                };
                if !can_settle_without_run && self.frames.len() >= self.max_call_stack_depth {
                    return Err(VmError::RangeError(
                        "Maximum call stack size exceeded".into(),
                    ));
                }
                self.tick_work()?;
                let req = {
                    let ExoticData::Generator(gen) = self.heap.exotics.get_mut(ex) else {
                        break;
                    };
                    let Some(req) = gen.requests.pop_front() else {
                        break;
                    };
                    gen.current_request = Some(req.promise);
                    gen.status = GeneratorStatus::Executing;
                    req
                };
                self.heap.write_barrier(JsValue::from_object(req.promise));
                self.heap.write_barrier(req.arg);
                match req.mode {
                    ResumeMode::Return(value) => {
                        if status == GeneratorStatus::SuspendedYield {
                            self.start_async_generator_return(gen_id, value)?;
                        } else {
                            self.complete_async_generator_with_value(gen_id, value)?;
                        }
                    }
                    ResumeMode::Throw(err) if status == GeneratorStatus::SuspendedStart => {
                        self.complete_async_generator_with_reject(gen_id, err);
                    }
                    ResumeMode::Next(arg) => {
                        self.resume_async_generator_request(gen_id, status, ResumeMode::Next(arg))?;
                    }
                    ResumeMode::Throw(err) => {
                        self.resume_async_generator_request(
                            gen_id,
                            status,
                            ResumeMode::Throw(err),
                        )?;
                    }
                }
            }
            Ok(())
        })();
        self.pop_roots(root_mark);
        result
    }

    fn resume_async_generator_frame(
        &mut self,
        snap: SuspendedAsyncFrame,
        settled_val: JsValue,
        is_reject: bool,
    ) -> Result<(), VmError> {
        let SuspendedAsyncFrame {
            proto_id,
            func_val,
            realm,
            pc,
            resume_reg,
            resume_mode_reg,
            regs,
            this_val,
            new_target,
            this_cell,
            super_init_cell,
            this_placeholder_cell,
            upvalues,
            raw_args,
            generator_id,
            kind,
            suspended_upvalues,
            ..
        } = snap;
        let Some(gen_id) = generator_id else {
            return Ok(());
        };
        if !self.is_realm_alive(realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        let root_mark = self.push_root(JsValue::from_object(gen_id));
        self.push_root(settled_val);
        let result = (|| -> Result<(), VmError> {
            if !self.heap.objects.is_live(gen_id.0) || !self.generator_is_async(gen_id) {
                return Ok(());
            }
            if kind == SuspendedAsyncKind::Yield && !is_reject {
                for &v in &regs {
                    self.heap.write_barrier(v);
                }
                self.heap.write_barrier(this_val);
                for &v in &raw_args {
                    self.heap.write_barrier(v);
                }
                let mut regs = Some(regs);
                let mut upvalues = Some(upvalues);
                let mut raw_args = Some(raw_args);
                let (gen_realm, request) = {
                    let ex = self.heap.objects.get(gen_id.0).exotic;
                    let ExoticData::Generator(gen) = self.heap.exotics.get_mut(ex) else {
                        return Ok(());
                    };
                    if gen.status != GeneratorStatus::Executing {
                        return Ok(());
                    }
                    gen.status = GeneratorStatus::SuspendedYield;
                    gen.func_val = func_val;
                    gen.pc = pc;
                    gen.resume_reg = resume_reg;
                    gen.resume_mode_reg = resume_mode_reg;
                    if let Some(regs) = regs.take() {
                        gen.regs = regs;
                    }
                    gen.this_val = this_val;
                    if let Some(upvalues) = upvalues.take() {
                        gen.upvalues = upvalues;
                    }
                    if let Some(raw_args) = raw_args.take() {
                        gen.raw_args = raw_args;
                    }
                    gen.suspended_upvalues = suspended_upvalues;
                    (gen.realm, gen.current_request.take())
                };
                if let Some(promise) = request {
                    self.push_root(JsValue::from_object(promise));
                    let iter_result = make_iter_result(self, gen_realm, settled_val, false);
                    self.push_root(iter_result);
                    resolve_promise(self, promise, iter_result)?;
                }
                self.async_generator_pump(gen_id)?;
                return Ok(());
            }
            if self.frames.len() >= self.max_call_stack_depth {
                let reason = make_error(
                    self,
                    realm,
                    AtomId::RANGE_ERROR,
                    "Maximum call stack size exceeded",
                );
                self.push_root(reason);
                self.complete_async_generator_with_reject(gen_id, reason);
                self.async_generator_pump(gen_id)?;
                return Err(VmError::RangeError(
                    "Maximum call stack size exceeded".into(),
                ));
            }
            let max_regs = regs.len();
            let reg_base = self.regs.len();
            let base_depth = self.frames.len();
            self.regs.extend_from_slice(&regs);
            self.restore_upvalues(reg_base, &suspended_upvalues);
            self.frames.push(CallFrame {
                proto_id,
                func_val,
                realm,
                pc,
                reg_base,
                max_regs,
                ret_reg: 0,
                this_val,
                new_target,
                upvalues,
                raw_args,
                async_promise: None,
                active_generator: Some(gen_id),
                is_top: true,
                is_construct: false,
                is_super_construct: false,
                module_ns: None,
                module_entry_initial: false,
                this_cell,
                super_init_cell,
                super_bind_throws: false,
                this_placeholder_cell,
            });
            if is_reject {
                if let Some(mode_reg) = resume_mode_reg {
                    if resume_reg < max_regs {
                        self.regs[reg_base + resume_reg] = settled_val;
                    }
                    if mode_reg < max_regs {
                        self.regs[reg_base + mode_reg] = JsValue::from_int32(1);
                    }
                } else if let Err(err) =
                    self.handle_exception(base_depth, realm, VmError::Throw(settled_val))
                {
                    match err {
                        VmError::Interrupted | VmError::OutOfMemory => return Err(err),
                        other => {
                            let reason = self.vm_error_to_thrown(realm, other)?;
                            self.complete_async_generator_with_reject(gen_id, reason);
                            self.async_generator_pump(gen_id)?;
                            return Ok(());
                        }
                    }
                }
            } else if kind == SuspendedAsyncKind::Return {
                if let Some(mode_reg) = resume_mode_reg {
                    if resume_reg < max_regs {
                        self.regs[reg_base + resume_reg] = settled_val;
                    }
                    if mode_reg < max_regs {
                        self.regs[reg_base + mode_reg] = JsValue::from_int32(2);
                    }
                } else {
                    let marker = self.make_return_completion(settled_val);
                    let marker_root = self.push_root(marker);
                    let outcome = self.handle_exception(base_depth, realm, VmError::Throw(marker));
                    self.pop_roots(marker_root);
                    if let Err(err) = outcome {
                        match err {
                            VmError::Interrupted | VmError::OutOfMemory => return Err(err),
                            other => {
                                let reason = self.vm_error_to_thrown(realm, other)?;
                                self.complete_async_generator_with_reject(gen_id, reason);
                                self.async_generator_pump(gen_id)?;
                                return Ok(());
                            }
                        }
                    }
                }
            } else if resume_reg < max_regs {
                self.regs[reg_base + resume_reg] = settled_val;
            }
            if self.frames.len() <= base_depth {
                self.async_generator_pump(gen_id)?;
                return Ok(());
            }
            match self.run_loop(base_depth) {
                Ok(_) => {}
                Err(err @ (VmError::Interrupted | VmError::OutOfMemory)) => {
                    self.close_upvalues_from(reg_base);
                    self.regs.truncate(reg_base);
                    while self.frames.len() > base_depth {
                        self.frames.pop();
                    }
                    return Err(err);
                }
                Err(err) => {
                    self.close_upvalues_from(reg_base);
                    self.regs.truncate(reg_base);
                    while self.frames.len() > base_depth {
                        self.frames.pop();
                    }
                    let still_executing = {
                        let ex = self.heap.objects.get(gen_id.0).exotic;
                        ex != ObjectRecord::NO_EXOTIC
                            && matches!(
                                self.heap.exotics.get(ex),
                                ExoticData::Generator(gen)
                                    if gen.status == GeneratorStatus::Executing
                            )
                    };
                    if still_executing {
                        let reason = self.vm_error_to_thrown(realm, err)?;
                        self.complete_async_generator_with_reject(gen_id, reason);
                    }
                }
            }
            self.async_generator_pump(gen_id)?;
            Ok(())
        })();
        self.pop_roots(root_mark);
        result
    }

    fn resume_async_frame(
        &mut self,
        frame_id: AsyncFrameId,
        settled_val: JsValue,
        is_reject: bool,
    ) -> Result<(), VmError> {
        let snap = self.heap.async_frames.get(frame_id.0).clone();
        if snap.generator_id.is_some() {
            return self.resume_async_generator_frame(snap, settled_val, is_reject);
        }
        let Some(promise) = snap.promise else {
            return Ok(());
        };
        if !self.is_realm_alive(snap.realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        let module_context = snap.module_ns.and_then(|ns| {
            self.realms
                .get(snap.realm.0 as usize)
                .and_then(|rd| rd.module_records.get(&ns))
                .map(|record| (record.canonical_id.clone(), ns, record.import_meta))
        });
        if snap.module_ns.is_some() && module_context.is_none() {
            return Err(VmError::RuntimeError(
                "module context is no longer available".into(),
            ));
        }
        if let Some((canonical_id, namespace, import_meta)) = module_context {
            self.module_stack
                .push((canonical_id, namespace, import_meta));
        }
        let result = (|| -> Result<(), VmError> {
            if self.frames.len() >= self.max_call_stack_depth {
                return Err(VmError::RangeError(
                    "Maximum call stack size exceeded".into(),
                ));
            }
            let max_regs = snap.regs.len();
            let reg_base = self.regs.len();
            self.regs.extend_from_slice(&snap.regs);
            self.restore_upvalues(reg_base, &snap.suspended_upvalues);
            let base_depth = self.frames.len();
            self.frames.push(CallFrame {
                proto_id: snap.proto_id,
                func_val: snap.func_val,
                realm: snap.realm,
                pc: snap.pc,
                reg_base,
                max_regs,
                ret_reg: 0,
                this_val: snap.this_val,
                new_target: snap.new_target,
                upvalues: snap.upvalues.clone(),
                raw_args: snap.raw_args.clone(),
                async_promise: Some(promise),
                active_generator: None,
                is_top: true,
                is_construct: false,
                is_super_construct: false,
                module_ns: snap.module_ns,
                module_entry_initial: false,
                this_cell: snap.this_cell,
                super_init_cell: snap.super_init_cell,
                super_bind_throws: false,
                this_placeholder_cell: snap.this_placeholder_cell,
            });
            if is_reject {
                if let Err(err) =
                    self.handle_exception(base_depth, snap.realm, VmError::Throw(settled_val))
                {
                    let reason = self.vm_error_to_thrown(snap.realm, err)?;
                    reject_promise(self, promise, reason);
                    return Ok(());
                }
            } else if snap.resume_reg < max_regs {
                self.regs[reg_base + snap.resume_reg] = settled_val;
            }
            if self.frames.len() <= base_depth {
                return Ok(());
            }
            let res = self.run_loop(base_depth);
            if let Err(err) = res {
                match err {
                    VmError::Interrupted | VmError::OutOfMemory => return Err(err),
                    other => {
                        let reason = self.vm_error_to_thrown(snap.realm, other)?;
                        reject_promise(self, promise, reason);
                    }
                }
            }
            Ok(())
        })();
        if snap.module_ns.is_some() {
            self.module_stack.pop();
        }
        result
    }

    pub(crate) fn atom_utf16_units(&self, atom: AtomId) -> Vec<u16> {
        self.atoms
            .utf16_units(atom)
            .map(|units| units.to_vec())
            .unwrap_or_else(|| self.atoms.get(atom).encode_utf16().collect())
    }

    fn convert_to_property_key(
        &mut self,
        realm: RealmId,
        val: JsValue,
    ) -> Result<JsValue, VmError> {
        if val.is_symbol() || val.is_string() {
            return Ok(val);
        }
        let prim = self.to_primitive(realm, val, "string")?;
        if prim.is_symbol() || prim.is_string() {
            return Ok(prim);
        }
        let s = self.format_value(prim);
        Ok(self.alloc_string_value(&s))
    }

    pub fn value_to_prop_key(&mut self, val: JsValue) -> PropKey {
        if let Some(sym) = val.as_symbol() {
            PropKey::Symbol(sym)
        } else if val.is_string() {
            let units = crate::string::js_string_utf16(self, val).unwrap_or_default();
            PropKey::Atom(self.atoms.intern_utf16(&units))
        } else if val.is_object() {
            let realm = self.default_realm();
            match self.to_primitive(realm, val, "string") {
                Ok(prim) => {
                    if let Some(sym) = prim.as_symbol() {
                        PropKey::Symbol(sym)
                    } else if prim.is_string() {
                        let units = crate::string::js_string_utf16(self, prim).unwrap_or_default();
                        PropKey::Atom(self.atoms.intern_utf16(&units))
                    } else {
                        let s = self.format_value(prim);
                        PropKey::Atom(self.atoms.intern(&s))
                    }
                }
                Err(_) => {
                    let s = self.format_value(val);
                    PropKey::Atom(self.atoms.intern(&s))
                }
            }
        } else {
            let s = self.format_value(val);
            PropKey::Atom(self.atoms.intern(&s))
        }
    }

    pub fn compile(&mut self, source: &str, dump_bc: bool) -> Result<BytecodeChunk, String> {
        self.compile_script_with_strict(source, dump_bc, false)
    }

    fn compile_script_with_strict(
        &mut self,
        source: &str,
        dump_bc: bool,
        inherited_strict: bool,
    ) -> Result<BytecodeChunk, String> {
        let mut ast_arena = AstArena::new();
        let program =
            parse_script_with_strict(source, &mut self.atoms, &mut ast_arena, inherited_strict)
                .map_err(|e| {
                    format!(
                        "SyntaxError: {} (at {}..{})",
                        e.message, e.span.start, e.span.end
                    )
                })?;
        let chunk = compile_program(&program, &ast_arena).map_err(|e| {
            format!(
                "SyntaxError: {} (at {}..{})",
                e.message, e.span.start, e.span.end
            )
        })?;
        ast_arena.clear();
        if dump_bc {
            self.last_disasm = Some(disassemble_chunk(&chunk, &self.atoms));
        }
        Ok(chunk)
    }

    pub fn compile_module(&mut self, source: &str, dump_bc: bool) -> Result<BytecodeChunk, String> {
        let mut ast_arena = AstArena::new();
        let program = parse_module(source, &mut self.atoms, &mut ast_arena).map_err(|e| {
            format!(
                "SyntaxError: {} (at {}..{})",
                e.message, e.span.start, e.span.end
            )
        })?;
        let chunk = compile_module(&program, &ast_arena).map_err(|e| {
            format!(
                "SyntaxError: {} (at {}..{})",
                e.message, e.span.start, e.span.end
            )
        })?;
        ast_arena.clear();
        if dump_bc {
            self.last_disasm = Some(disassemble_chunk(&chunk, &self.atoms));
        }
        Ok(chunk)
    }

    pub(crate) fn current_strict(&self) -> bool {
        self.frames
            .last()
            .map(|f| self.heap.protos[f.proto_id as usize].is_strict)
            .unwrap_or(false)
    }

    pub fn mark_html_dda(&mut self, obj_id: ObjectId) -> bool {
        let ex = self.heap.objects.get(obj_id.0).exotic;
        if ex != ObjectRecord::NO_EXOTIC {
            return false;
        }
        let ex_id = self.heap.exotics.alloc(ExoticData::HtmlDda);
        self.heap.objects.get_mut(obj_id.0).exotic = ex_id;
        true
    }

    #[inline]
    pub fn is_html_dda(&self, val: JsValue) -> bool {
        let Some(obj_id) = val.as_object() else {
            return false;
        };
        let ex = self.heap.objects.get(obj_id.0).exotic;
        ex != ObjectRecord::NO_EXOTIC && matches!(self.heap.exotics.get(ex), ExoticData::HtmlDda)
    }

    pub fn eval_module(
        &mut self,
        realm: RealmId,
        referrer: &str,
        specifier: &str,
        source_override: Option<&str>,
        dump_bc: bool,
    ) -> Result<ObjectId, VmError> {
        if !self.is_realm_alive(realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        let referrer_units: Vec<u16> = referrer.encode_utf16().collect();
        let specifier_units: Vec<u16> = specifier.encode_utf16().collect();
        match self.prepare_module(
            realm,
            &referrer_units,
            &specifier_units,
            source_override,
            dump_bc,
        )? {
            ModuleResolution::Cached(namespace) => {
                if let Some(reason) = self.module_rejection_reason(realm, namespace) {
                    return Err(VmError::Throw(reason));
                }
                Ok(namespace)
            }
            ModuleResolution::Fresh(prepared) => self.run_prepared_module(realm, prepared),
        }
    }

    fn prepare_module(
        &mut self,
        realm: RealmId,
        referrer_units: &[u16],
        specifier_units: &[u16],
        source_override: Option<&str>,
        dump_bc: bool,
    ) -> Result<ModuleResolution, VmError> {
        if !self.is_realm_alive(realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        let (canonical_id, source) = if let Some(s) = source_override {
            (String::from_utf16_lossy(specifier_units), s.to_string())
        } else {
            if let Some(resolved) = self
                .hooks
                .resolve_module_utf16(referrer_units, specifier_units)
            {
                if let Some(&cached) = self.realms[realm.0 as usize].module_cache.get(&resolved) {
                    return Ok(ModuleResolution::Cached(cached));
                }
            }
            let loaded = self
                .hooks
                .load_module_utf16(referrer_units, specifier_units)
                .map_err(VmError::RuntimeError)?;
            if let Some(&cached) = self.realms[realm.0 as usize].module_cache.get(&loaded.0) {
                return Ok(ModuleResolution::Cached(cached));
            }
            loaded
        };
        let chunk = self
            .compile_module(&source, dump_bc)
            .map_err(VmError::SyntaxError)?;
        let object_proto = self.realms[realm.0 as usize].object_proto;
        // Module namespace objects have a null [[Prototype]].
        let namespace = self.heap.alloc_object(None);
        let ns_root = self.push_root(JsValue::from_object(namespace));
        let import_meta_obj = self.heap.alloc_object(Some(object_proto));
        let meta_root = self.push_root(JsValue::from_object(import_meta_obj));
        let url_val = self.alloc_string_value(&canonical_id);
        self.heap
            .set_own_property(import_meta_obj, self.atoms.intern("url"), url_val);
        let resolve_atom = self.atoms.intern("resolve");
        let resolve_fn = self
            .heap
            .register_native_fn(resolve_atom, native_import_meta_resolve);
        self.heap.set_own_property(
            import_meta_obj,
            resolve_atom,
            JsValue::from_native_fn(resolve_fn),
        );
        self.pop_roots(meta_root);
        self.pop_roots(ns_root);

        let record = ModuleRecord {
            namespace,
            canonical_id: canonical_id.clone(),
            import_meta: import_meta_obj,
            exports: HashMap::new(),
            star_specifiers: Vec::new(),
            imports_by_spec: HashMap::new(),
            resolved_exports: HashMap::new(),
            eval_promise: None,
            finalized: false,
        };
        self.heap.write_barrier(JsValue::from_object(namespace));
        self.heap
            .write_barrier(JsValue::from_object(import_meta_obj));
        {
            let realm_data = &mut self.realms[realm.0 as usize];
            let old = realm_data
                .module_cache
                .insert(canonical_id.clone(), namespace);
            if let Some(old_ns) = old {
                if old_ns != namespace {
                    realm_data.module_records.remove(&old_ns);
                    realm_data.cell_exports.retain(|_, list| {
                        list.retain(|(ns, _)| *ns != old_ns);
                        !list.is_empty()
                    });
                }
            }
            realm_data.module_records.insert(namespace, record);
        }
        Ok(ModuleResolution::Fresh(PreparedModule {
            namespace,
            chunk,
            canonical_id,
            import_meta: import_meta_obj,
        }))
    }

    fn module_rejection_reason(&self, realm: RealmId, namespace: ObjectId) -> Option<JsValue> {
        let record = self
            .realms
            .get(realm.0 as usize)?
            .module_records
            .get(&namespace)?;
        let promise = record.eval_promise?;
        let ex = self.heap.objects.get(promise.0).exotic;
        if ex == ObjectRecord::NO_EXOTIC {
            return None;
        }
        match self.heap.exotics.get(ex) {
            ExoticData::Promise(rec) => match rec.state {
                PromiseState::Rejected(reason) => Some(reason),
                _ => None,
            },
            _ => None,
        }
    }

    fn module_eval_promise_state(
        &self,
        realm: RealmId,
        namespace: ObjectId,
    ) -> Option<(ObjectId, PromiseState)> {
        let record = self
            .realms
            .get(realm.0 as usize)?
            .module_records
            .get(&namespace)?;
        let promise = record.eval_promise?;
        let ex = self.heap.objects.get(promise.0).exotic;
        if ex == ObjectRecord::NO_EXOTIC {
            return Some((
                promise,
                PromiseState::Fulfilled(JsValue::from_object(namespace)),
            ));
        }
        match self.heap.exotics.get(ex) {
            ExoticData::Promise(rec) => Some((promise, rec.state.clone())),
            _ => None,
        }
    }

    fn new_binding_cell(&mut self, initial: JsValue) -> ObjectId {
        let cell = self.heap.alloc_object(None);
        self.heap
            .set_own_property(cell, AtomId::CELL_VALUE, initial);
        cell
    }

    #[inline]
    fn binding_cell_get(&self, cell: ObjectId) -> JsValue {
        self.heap.get_property(cell, AtomId::CELL_VALUE)
    }

    fn binding_cell_set(&mut self, realm: RealmId, cell: ObjectId, value: JsValue) {
        self.heap.set_own_property(cell, AtomId::CELL_VALUE, value);
        let mirrors = self
            .realms
            .get(realm.0 as usize)
            .and_then(|rd| rd.cell_exports.get(&cell))
            .cloned();
        if let Some(mirrors) = mirrors {
            for (namespace, name) in mirrors {
                self.heap
                    .force_set_own_property_value(namespace, name.into(), value);
            }
        }
    }

    fn resolve_module_export_cell(
        &self,
        realm: RealmId,
        module_ns: ObjectId,
        name: AtomId,
        visited: &mut Vec<(ObjectId, AtomId)>,
    ) -> Option<ObjectId> {
        if visited.contains(&(module_ns, name)) {
            return None;
        }
        visited.push((module_ns, name));
        let rec = self
            .realms
            .get(realm.0 as usize)?
            .module_records
            .get(&module_ns)?;
        if rec.finalized {
            return rec.resolved_exports.get(&name).copied();
        }
        if let Some(entry) = rec.exports.get(&name) {
            return match entry {
                ModuleExportEntry::Local { cell } => Some(*cell),
                ModuleExportEntry::Specifier {
                    specifier,
                    name: target_name,
                } => rec.imports_by_spec.get(specifier).and_then(|&target_ns| {
                    self.resolve_module_export_cell(realm, target_ns, *target_name, visited)
                }),
                ModuleExportEntry::Ambiguous => None,
            };
        }
        for &spec in &rec.star_specifiers {
            if let Some(&target_ns) = rec.imports_by_spec.get(&spec) {
                if target_ns == module_ns {
                    continue;
                }
                if let Some(cell) = self.resolve_module_export_cell(realm, target_ns, name, visited)
                {
                    return Some(cell);
                }
            }
        }
        None
    }

    fn module_import_cell(
        &self,
        realm: RealmId,
        module_ns: ObjectId,
        name: AtomId,
    ) -> Result<ObjectId, VmError> {
        let Some(rec) = self
            .realms
            .get(realm.0 as usize)
            .and_then(|rd| rd.module_records.get(&module_ns))
        else {
            return Err(VmError::SyntaxError(
                "Cannot import binding from a non-module namespace".into(),
            ));
        };
        let cell = if rec.finalized {
            rec.resolved_exports.get(&name).copied()
        } else {
            let mut visited = Vec::new();
            self.resolve_module_export_cell(realm, module_ns, name, &mut visited)
        };
        cell.ok_or_else(|| {
            VmError::SyntaxError(format!(
                "The requested module does not provide an export named '{}'",
                self.atoms.get(name)
            ))
        })
    }

    fn collect_effective_exports(
        &self,
        realm: RealmId,
        module_ns: ObjectId,
        visiting: &mut Vec<ObjectId>,
    ) -> HashMap<AtomId, ObjectId> {
        let Some(rec) = self
            .realms
            .get(realm.0 as usize)
            .and_then(|r| r.module_records.get(&module_ns))
        else {
            return HashMap::new();
        };
        if rec.finalized {
            return rec.resolved_exports.clone();
        }
        if visiting.contains(&module_ns) {
            return HashMap::new();
        }
        visiting.push(module_ns);
        let mut out: HashMap<AtomId, ObjectId> = HashMap::new();
        let mut direct_names: Vec<AtomId> = Vec::new();
        for (&name, entry) in &rec.exports {
            direct_names.push(name);
            match entry {
                ModuleExportEntry::Local { cell } => {
                    out.insert(name, *cell);
                }
                ModuleExportEntry::Specifier {
                    specifier,
                    name: imported,
                } => {
                    if let Some(&target_ns) = rec.imports_by_spec.get(specifier) {
                        let mut visited = Vec::new();
                        if let Some(cell) = self.resolve_module_export_cell(
                            realm,
                            target_ns,
                            *imported,
                            &mut visited,
                        ) {
                            out.insert(name, cell);
                        }
                    }
                }
                ModuleExportEntry::Ambiguous => {}
            }
        }
        let mut ambiguous: Vec<AtomId> = Vec::new();
        for &spec in &rec.star_specifiers {
            let Some(&target_ns) = rec.imports_by_spec.get(&spec) else {
                continue;
            };
            if target_ns == module_ns {
                continue;
            }
            let target_map = self.collect_effective_exports(realm, target_ns, visiting);
            for (name, cell) in target_map {
                if name == AtomId::DEFAULT
                    || direct_names.contains(&name)
                    || ambiguous.contains(&name)
                {
                    continue;
                }
                if let Some(existing) = out.get(&name) {
                    if *existing != cell {
                        out.remove(&name);
                        ambiguous.push(name);
                    }
                } else {
                    out.insert(name, cell);
                }
            }
        }
        visiting.pop();
        out
    }

    fn finalize_current_module(&mut self, realm: RealmId, partial: bool) -> Result<(), VmError> {
        let Some(&(_, module_ns, _)) = self.module_stack.last() else {
            return Err(VmError::SyntaxError(
                "export statement outside module".into(),
            ));
        };
        let Some(rec) = self
            .realms
            .get(realm.0 as usize)
            .and_then(|r| r.module_records.get(&module_ns))
            .cloned()
        else {
            return Err(VmError::RuntimeError("missing module record".into()));
        };
        let mut resolved: HashMap<AtomId, ObjectId> = HashMap::new();
        for (&name, entry) in &rec.exports {
            match entry {
                ModuleExportEntry::Local { cell } => {
                    resolved.insert(name, *cell);
                }
                ModuleExportEntry::Specifier {
                    specifier,
                    name: imported,
                } => {
                    if partial {
                        continue;
                    }
                    let Some(&target_ns) = rec.imports_by_spec.get(specifier) else {
                        return Err(VmError::SyntaxError(format!(
                            "cannot resolve module specifier for re-export '{}'",
                            self.atoms.get(name)
                        )));
                    };
                    let mut visited = Vec::new();
                    let Some(cell) =
                        self.resolve_module_export_cell(realm, target_ns, *imported, &mut visited)
                    else {
                        return Err(VmError::SyntaxError(format!(
                            "The requested module does not provide an export named '{}'",
                            self.atoms.get(*imported)
                        )));
                    };
                    resolved.insert(name, cell);
                }
                ModuleExportEntry::Ambiguous => {}
            }
        }
        if !partial {
            let direct_names: Vec<AtomId> = rec.exports.keys().copied().collect();
            let mut ambiguous: Vec<AtomId> = Vec::new();
            let mut visiting = vec![module_ns];
            for &spec in &rec.star_specifiers {
                let Some(&target_ns) = rec.imports_by_spec.get(&spec) else {
                    return Err(VmError::SyntaxError(
                        "cannot resolve export * source module".into(),
                    ));
                };
                if target_ns == module_ns {
                    continue;
                }
                let target_map = self.collect_effective_exports(realm, target_ns, &mut visiting);
                for (name, cell) in target_map {
                    if name == AtomId::DEFAULT
                        || direct_names.contains(&name)
                        || ambiguous.contains(&name)
                    {
                        continue;
                    }
                    if let Some(existing) = resolved.get(&name) {
                        if *existing != cell {
                            resolved.remove(&name);
                            ambiguous.push(name);
                        }
                    } else {
                        resolved.insert(name, cell);
                    }
                }
            }
            for &cell in resolved.values() {
                self.heap.write_barrier(JsValue::from_object(cell));
            }
            if let Some(r) = self
                .realms
                .get_mut(realm.0 as usize)
                .and_then(|rd| rd.module_records.get_mut(&module_ns))
            {
                r.resolved_exports = resolved.clone();
                r.finalized = true;
            }
        }
        let mut names: Vec<AtomId> = resolved.keys().copied().collect();
        names.sort_by(|a, b| {
            self.atoms
                .get(*a)
                .encode_utf16()
                .collect::<Vec<u16>>()
                .cmp(&self.atoms.get(*b).encode_utf16().collect::<Vec<u16>>())
        });
        for name in names {
            if self.heap.has_own_property(module_ns, name.into()) {
                continue;
            }
            let cell = resolved[&name];
            let initial = self.binding_cell_get(cell);
            self.heap.set_own_property_with_flags(
                module_ns,
                name.into(),
                initial,
                PropertyFlags(PropertyFlags::WRITABLE | PropertyFlags::ENUMERABLE),
            );
            if let Some(realm_data) = self.realms.get_mut(realm.0 as usize) {
                realm_data
                    .cell_exports
                    .entry(cell)
                    .or_default()
                    .push((module_ns, name));
            }
            self.heap.write_barrier(JsValue::from_object(cell));
            self.heap.write_barrier(JsValue::from_object(module_ns));
        }
        let tag_val = self.alloc_string_value("Module");
        self.heap.set_own_property_with_flags(
            module_ns,
            PropKey::Symbol(SymbolId::TO_STRING_TAG),
            tag_val,
            PropertyFlags::NON_ENUM_CONST,
        );
        self.heap.prevent_extensions(module_ns);
        Ok(())
    }

    fn run_prepared_module(
        &mut self,
        realm: RealmId,
        prepared: PreparedModule,
    ) -> Result<ObjectId, VmError> {
        let PreparedModule {
            namespace,
            chunk,
            canonical_id,
            import_meta,
        } = prepared;
        self.module_stack
            .push((canonical_id.clone(), namespace, import_meta));
        let res = self.execute_module_chunk(realm, namespace, chunk, JsValue::UNDEFINED);
        self.module_stack.pop();
        match res {
            Ok(()) => Ok(namespace),
            Err(err) => {
                {
                    let realm_data = &mut self.realms[realm.0 as usize];
                    if realm_data.module_cache.get(&canonical_id) == Some(&namespace) {
                        realm_data.module_cache.remove(&canonical_id);
                    }
                    realm_data.module_records.remove(&namespace);
                    realm_data.cell_exports.retain(|_, list| {
                        list.retain(|(ns, _)| *ns != namespace);
                        !list.is_empty()
                    });
                }
                Err(err)
            }
        }
    }

    pub fn eval_script(
        &mut self,
        realm: RealmId,
        source: &str,
        dump_bc: bool,
    ) -> Result<JsValue, VmError> {
        if !self.is_realm_alive(realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        let chunk = self
            .compile(source, dump_bc)
            .map_err(VmError::SyntaxError)?;
        self.execute_chunk(realm, chunk)
    }

    pub(crate) fn eval_script_with_strict(
        &mut self,
        realm: RealmId,
        source: &str,
        dump_bc: bool,
        inherited_strict: bool,
    ) -> Result<JsValue, VmError> {
        if !self.is_realm_alive(realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        let chunk = self
            .compile_script_with_strict(source, dump_bc, inherited_strict)
            .map_err(VmError::SyntaxError)?;
        self.execute_chunk(realm, chunk)
    }

    fn is_intrinsic_eval(&self, callee: JsValue) -> bool {
        callee
            .as_native_fn()
            .and_then(|id| self.heap.native_fn(id))
            .is_some_and(|entry| entry.is_eval)
    }

    #[allow(clippy::too_many_arguments)]
    fn direct_eval(
        &mut self,
        realm: RealmId,
        caller_frame_idx: usize,
        site_idx: usize,
        args: &[JsValue],
    ) -> Result<JsValue, VmError> {
        let Some(&first) = args.first() else {
            return Ok(JsValue::UNDEFINED);
        };
        if !first.is_string() {
            return Ok(first);
        }
        let src = self.format_value(first);
        let caller_proto_id = self.frames[caller_frame_idx].proto_id;
        let caller_strict = self.heap.protos[caller_proto_id as usize].is_strict;
        let caller_reg_base = self.frames[caller_frame_idx].reg_base;
        let caller_upvalues = self.frames[caller_frame_idx].upvalues.clone();
        let caller_this = self.frame_this_value(caller_frame_idx);
        let caller_new_target = self.frames[caller_frame_idx].new_target;
        let site = self.heap.protos[caller_proto_id as usize]
            .eval_sites
            .get(site_idx)
            .cloned()
            .ok_or_else(|| VmError::RuntimeError("direct eval site metadata missing".into()))?;

        enum ScopeLayout {
            Env(u16),
            With(usize),
        }
        let with_len = site.with_sources.len();
        let max_level = site
            .bindings
            .iter()
            .map(|binding| binding.with_level as usize)
            .max()
            .unwrap_or(0);
        let levels = max_level.max(with_len);
        let mut layout = Vec::new();
        for level in 0..=levels {
            if site
                .bindings
                .iter()
                .any(|binding| binding.with_level as usize == level)
            {
                layout.push(ScopeLayout::Env(level as u16));
            }
            if level < with_len {
                layout.push(ScopeLayout::With(level));
            }
        }
        let outer_callable: Vec<bool> = layout
            .iter()
            .map(|scope| match scope {
                ScopeLayout::Env(_) => false,
                ScopeLayout::With(index) => site.with_sources[*index].callable,
            })
            .collect();

        let mut ast_arena = AstArena::new();
        let program =
            parse_script_with_strict(&src, &mut self.atoms, &mut ast_arena, caller_strict)
                .map_err(|e| {
                    VmError::SyntaxError(format!(
                        "SyntaxError: {} (at {}..{})",
                        e.message, e.span.start, e.span.end
                    ))
                })?;
        if !program.is_strict {
            let caller_top = self.frames[caller_frame_idx].is_top;
            for name in eval_var_declared_names(&program, &ast_arena) {
                let conflicts = site.bindings.iter().any(|binding| {
                    binding.name == name
                        && (binding.is_lexical || (binding.is_param && site.in_params))
                }) || (caller_top
                    && self.realms[realm.0 as usize]
                        .global_lexicals
                        .contains_key(&name));
                if conflicts {
                    return Err(VmError::SyntaxError(format!(
                        "Identifier '{}' has already been declared",
                        self.atoms.get(name)
                    )));
                }
            }
        }
        let chunk = compile_eval_program(&program, &ast_arena, &outer_callable).map_err(|e| {
            VmError::SyntaxError(format!(
                "SyntaxError: {} (at {}..{})",
                e.message, e.span.start, e.span.end
            ))
        })?;
        drop(program);
        ast_arena.clear();

        let mut scope_values = Vec::with_capacity(layout.len());
        for scope in &layout {
            match *scope {
                ScopeLayout::Env(level) => {
                    let obj_id = self.heap.alloc_object(None);
                    let obj_val = JsValue::from_object(obj_id);
                    for binding in &site.bindings {
                        if binding.with_level != level {
                            continue;
                        }
                        let uv = match binding.source {
                            EvalSource::Local(slot) => {
                                let abs = caller_reg_base.checked_add(slot as usize).ok_or_else(
                                    || VmError::RuntimeError("eval binding slot overflow".into()),
                                )?;
                                if abs >= self.regs.len() {
                                    return Err(VmError::RuntimeError(
                                        "eval binding slot out of range".into(),
                                    ));
                                }
                                self.capture_upvalue(abs)
                            }
                            EvalSource::Upvalue(index) => {
                                *caller_upvalues.get(index as usize).ok_or_else(|| {
                                    VmError::RuntimeError(
                                        "eval binding upvalue out of range".into(),
                                    )
                                })?
                            }
                        };
                        let getter = self.heap.register_native_kind(
                            binding.name,
                            NativeKind::EvalBindingGet {
                                uv,
                                is_cell: binding.is_cell,
                                name: binding.name,
                            },
                        );
                        let setter = self.heap.register_native_kind(
                            binding.name,
                            NativeKind::EvalBindingSet {
                                uv,
                                is_cell: binding.is_cell,
                                is_const: binding.is_const,
                                is_function_name: binding.is_function_name,
                                name: binding.name,
                            },
                        );
                        self.heap.define_accessor_with_flags(
                            obj_id,
                            binding.name.into(),
                            Some(JsValue::from_native_fn(getter)),
                            Some(JsValue::from_native_fn(setter)),
                            PropertyFlags::NON_ENUM_CONST,
                        );
                    }
                    scope_values.push(obj_val);
                }
                ScopeLayout::With(index) => {
                    let value = match site.with_sources[index].source {
                        EvalSource::Local(slot) => {
                            let abs =
                                caller_reg_base.checked_add(slot as usize).ok_or_else(|| {
                                    VmError::RuntimeError("eval with slot overflow".into())
                                })?;
                            if abs >= self.regs.len() {
                                return Err(VmError::RuntimeError(
                                    "eval with slot out of range".into(),
                                ));
                            }
                            self.regs[abs]
                        }
                        EvalSource::Upvalue(index) => {
                            let uv = *caller_upvalues.get(index as usize).ok_or_else(|| {
                                VmError::RuntimeError("eval with upvalue out of range".into())
                            })?;
                            self.upvalue_value(uv)
                        }
                    };
                    scope_values.push(value);
                }
            }
        }

        let root_mark = self.roots.len();
        for &value in &scope_values {
            self.push_root(value);
        }
        let result =
            self.execute_eval_chunk(realm, chunk, scope_values, caller_this, caller_new_target);
        self.pop_roots(root_mark);
        result
    }

    fn execute_eval_chunk(
        &mut self,
        realm: RealmId,
        chunk: BytecodeChunk,
        scope_values: Vec<JsValue>,
        this_val: JsValue,
        new_target: JsValue,
    ) -> Result<JsValue, VmError> {
        if !self.is_realm_alive(realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        let base_proto_id = self.heap.protos.len() as u32;
        let entry_local = chunk.entry_proto;
        for mut proto in chunk.protos {
            for nested in &mut proto.nested_protos {
                *nested += base_proto_id;
            }
            self.heap.register_proto(proto);
        }
        let entry_proto_id = base_proto_id + entry_local;
        let (max_regs, scope_slots) = {
            let proto = &self.heap.protos[entry_proto_id as usize];
            (proto.max_regs as usize, proto.eval_scope_slots.clone())
        };
        if self.frames.len() >= self.max_call_stack_depth {
            return Err(VmError::RangeError(
                "Maximum call stack size exceeded".into(),
            ));
        }
        let reg_base = self.regs.len();
        self.regs.resize(reg_base + max_regs, JsValue::UNDEFINED);
        for (i, &slot) in scope_slots.iter().enumerate() {
            if let Some(&value) = scope_values.get(i) {
                let abs = reg_base + slot as usize;
                if abs < self.regs.len() {
                    self.regs[abs] = value;
                    self.heap.write_barrier(value);
                }
            }
        }
        self.frames.push(CallFrame {
            proto_id: entry_proto_id,
            func_val: JsValue::UNDEFINED,
            realm,
            pc: 0,
            reg_base,
            max_regs,
            ret_reg: 0,
            this_val,
            new_target,
            upvalues: Vec::new(),
            raw_args: Vec::new(),
            async_promise: None,
            active_generator: None,
            is_top: true,
            is_construct: false,
            is_super_construct: false,
            module_ns: None,
            module_entry_initial: false,
            this_cell: None,
            super_init_cell: None,
            super_bind_throws: false,
            this_placeholder_cell: None,
        });
        let result = self.run_loop(self.frames.len() - 1);
        if result.is_err() {
            self.close_upvalues_from(reg_base);
            self.regs.truncate(reg_base);
            while !self.frames.is_empty() && self.frames.last().unwrap().reg_base >= reg_base {
                self.frames.pop();
            }
        }
        result
    }

    pub fn execute_chunk(
        &mut self,
        realm: RealmId,
        chunk: BytecodeChunk,
    ) -> Result<JsValue, VmError> {
        if !self.is_realm_alive(realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        let global_this = JsValue::from_object(self.realms[realm.0 as usize].global_object);
        self.execute_chunk_with_this(realm, chunk, global_this)
    }

    fn execute_chunk_with_this(
        &mut self,
        realm: RealmId,
        chunk: BytecodeChunk,
        this_val: JsValue,
    ) -> Result<JsValue, VmError> {
        if !self.is_realm_alive(realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        if self.frames.is_empty() {
            self.fuel = self.max_fuel;
            self.interrupt.clear();
        }

        let base_proto_id = self.heap.protos.len() as u32;
        let entry_local = chunk.entry_proto;
        for mut proto in chunk.protos {
            for nested in &mut proto.nested_protos {
                *nested += base_proto_id;
            }
            self.heap.register_proto(proto);
        }
        let entry_proto_id = base_proto_id + entry_local;
        self.precheck_global_declarations(realm, entry_proto_id)?;
        let max_regs = self.heap.protos[entry_proto_id as usize].max_regs as usize;
        let reg_base = self.regs.len();
        self.regs.resize(reg_base + max_regs, JsValue::UNDEFINED);

        if self.frames.len() >= self.max_call_stack_depth {
            return Err(VmError::RangeError(
                "Maximum call stack size exceeded".into(),
            ));
        }

        self.frames.push(CallFrame {
            proto_id: entry_proto_id,
            func_val: JsValue::UNDEFINED,
            realm,
            pc: 0,
            reg_base,
            max_regs,
            ret_reg: 0,
            this_val,
            new_target: JsValue::UNDEFINED,
            upvalues: Vec::new(),
            raw_args: Vec::new(),
            async_promise: None,
            active_generator: None,
            is_top: true,
            is_construct: false,
            is_super_construct: false,
            module_ns: None,
            module_entry_initial: false,
            this_cell: None,
            super_init_cell: None,
            super_bind_throws: false,
            this_placeholder_cell: None,
        });

        let result = self.run_loop(self.frames.len() - 1);
        if result.is_err() {
            self.close_upvalues_from(reg_base);
            self.regs.truncate(reg_base);
            while !self.frames.is_empty() && self.frames.last().unwrap().reg_base >= reg_base {
                self.frames.pop();
            }
        }
        result
    }

    fn execute_module_chunk(
        &mut self,
        realm: RealmId,
        namespace: ObjectId,
        chunk: BytecodeChunk,
        this_val: JsValue,
    ) -> Result<(), VmError> {
        if !self.is_realm_alive(realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        if self.frames.is_empty() {
            self.fuel = self.max_fuel;
            self.interrupt.clear();
        }
        let base_proto_id = self.heap.protos.len() as u32;
        let entry_local = chunk.entry_proto;
        for mut proto in chunk.protos {
            for nested in &mut proto.nested_protos {
                *nested += base_proto_id;
            }
            self.heap.register_proto(proto);
        }
        let entry_proto_id = base_proto_id + entry_local;
        self.precheck_global_declarations(realm, entry_proto_id)?;
        let max_regs = self.heap.protos[entry_proto_id as usize].max_regs as usize;
        let reg_base = self.regs.len();
        self.regs.resize(reg_base + max_regs, JsValue::UNDEFINED);
        if self.frames.len() >= self.max_call_stack_depth {
            return Err(VmError::RangeError(
                "Maximum call stack size exceeded".into(),
            ));
        }
        self.gc_safepoint()?;
        let eval_promise = alloc_promise(self, realm);
        let promise_root = self.push_root(JsValue::from_object(eval_promise));
        if let Some(record) = self
            .realms
            .get_mut(realm.0 as usize)
            .and_then(|rd| rd.module_records.get_mut(&namespace))
        {
            record.eval_promise = Some(eval_promise);
        }
        self.heap.write_barrier(JsValue::from_object(eval_promise));
        self.frames.push(CallFrame {
            proto_id: entry_proto_id,
            func_val: JsValue::UNDEFINED,
            realm,
            pc: 0,
            reg_base,
            max_regs,
            ret_reg: 0,
            this_val,
            new_target: JsValue::UNDEFINED,
            upvalues: Vec::new(),
            raw_args: Vec::new(),
            async_promise: Some(eval_promise),
            active_generator: None,
            is_top: true,
            is_construct: false,
            is_super_construct: false,
            module_ns: Some(namespace),
            module_entry_initial: true,
            this_cell: None,
            super_init_cell: None,
            super_bind_throws: false,
            this_placeholder_cell: None,
        });
        let result = self.run_loop(self.frames.len() - 1);
        self.pop_roots(promise_root);
        if result.is_err() {
            self.close_upvalues_from(reg_base);
            self.regs.truncate(reg_base);
            while !self.frames.is_empty() && self.frames.last().unwrap().reg_base >= reg_base {
                self.frames.pop();
            }
        }
        result.map(|_| ())
    }

    fn precheck_global_declarations(&self, realm: RealmId, proto_id: u32) -> Result<(), VmError> {
        let proto = &self.heap.protos[proto_id as usize];
        let realm_data = &self.realms[realm.0 as usize];
        let global_obj = realm_data.global_object;
        let mut pc = 0usize;
        while pc < proto.code.len() {
            let inst = proto.code[pc];
            match inst.op() {
                OpCode::DeclareGlobalLexical => {
                    if let Constant::Atom(atom) = proto.constants[inst.bx() as usize] {
                        let name = self.atoms.get(atom);
                        if realm_data.global_lexicals.contains_key(&atom) {
                            return Err(VmError::SyntaxError(format!(
                                "Identifier '{name}' has already been declared"
                            )));
                        }
                        if let Some((_, flags)) =
                            self.heap.lookup_own_property_entry(global_obj, atom.into())
                        {
                            if !flags.is_configurable() {
                                return Err(VmError::SyntaxError(format!(
                                    "Identifier '{name}' has already been declared"
                                )));
                            }
                        }
                    }
                    pc += 1;
                }
                OpCode::DeclareGlobalVar => {
                    if let Constant::Atom(atom) = proto.constants[inst.bx() as usize] {
                        if realm_data.global_lexicals.contains_key(&atom) {
                            let name = self.atoms.get(atom);
                            return Err(VmError::SyntaxError(format!(
                                "Identifier '{name}' has already been declared"
                            )));
                        }
                    }
                    pc += 1;
                }
                OpCode::GetProp
                | OpCode::SetProp
                | OpCode::WithHasBinding
                | OpCode::WithGetBindingValue
                | OpCode::WithSetBindingValue
                | OpCode::CallEval
                | OpCode::CallEvalSpread
                | OpCode::CallEvalMethod
                | OpCode::CallEvalMethodSpread
                | OpCode::NewRegExp
                | OpCode::DefineAccessor
                | OpCode::ImportBinding
                | OpCode::RegisterReExport => pc += 2,
                _ => pc += 1,
            }
        }
        Ok(())
    }

    fn coerce_call_this(&self, realm: RealmId, this_val: JsValue, is_strict: bool) -> JsValue {
        if is_strict {
            return this_val;
        }
        if this_val.is_nullish() {
            JsValue::from_object(self.realms[realm.0 as usize].global_object)
        } else {
            this_val
        }
    }

    fn upvalue_value(&self, uv: UpvalueId) -> JsValue {
        match self.heap.upvalues.get(uv.0).state {
            UpvalueState::Open(slot) => self.regs[slot],
            UpvalueState::Closed(v) => v,
        }
    }

    fn eval_binding_get(
        &self,
        uv: UpvalueId,
        is_cell: bool,
        name: AtomId,
    ) -> Result<JsValue, VmError> {
        let raw = self.upvalue_value(uv);
        let value = if is_cell {
            let Some(cell) = raw.as_object() else {
                return Err(VmError::TypeError("invalid lexical binding cell".into()));
            };
            self.binding_cell_get(cell)
        } else {
            raw
        };
        if value.is_tdz() {
            return Err(VmError::ReferenceError(format!(
                "Cannot access '{}' before initialization",
                self.atoms.get(name)
            )));
        }
        Ok(value)
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_binding_set(
        &mut self,
        realm: RealmId,
        uv: UpvalueId,
        is_cell: bool,
        is_const: bool,
        is_function_name: bool,
        name: AtomId,
        value: JsValue,
    ) -> Result<(), VmError> {
        if is_function_name {
            if self.current_strict() {
                return Err(VmError::TypeError(
                    "Assignment to constant variable.".into(),
                ));
            }
            return Ok(());
        }
        if is_const {
            return Err(VmError::TypeError(
                "Assignment to constant variable.".into(),
            ));
        }
        if is_cell {
            let raw = self.upvalue_value(uv);
            let Some(cell) = raw.as_object() else {
                return Err(VmError::TypeError("invalid lexical binding cell".into()));
            };
            if self.binding_cell_get(cell).is_tdz() {
                return Err(VmError::ReferenceError(format!(
                    "Cannot access '{}' before initialization",
                    self.atoms.get(name)
                )));
            }
            self.binding_cell_set(realm, cell, value);
            return Ok(());
        }
        match self.heap.upvalues.get(uv.0).state {
            UpvalueState::Open(abs) => {
                if abs >= self.regs.len() {
                    return Err(VmError::ReferenceError(format!(
                        "Cannot access '{}' after frame exit",
                        self.atoms.get(name)
                    )));
                }
                if self.regs[abs].is_tdz() {
                    return Err(VmError::ReferenceError(format!(
                        "Cannot access '{}' before initialization",
                        self.atoms.get(name)
                    )));
                }
                self.heap.write_barrier(value);
                self.regs[abs] = value;
            }
            UpvalueState::Closed(current) => {
                if current.is_tdz() {
                    return Err(VmError::ReferenceError(format!(
                        "Cannot access '{}' before initialization",
                        self.atoms.get(name)
                    )));
                }
                self.heap.write_barrier(value);
                self.heap.upvalues.get_mut(uv.0).state = UpvalueState::Closed(value);
            }
        }
        Ok(())
    }

    fn frame_this_value(&self, frame_idx: usize) -> JsValue {
        if let Some(cell) = self.frames[frame_idx].this_cell {
            self.upvalue_value(cell)
        } else {
            self.frames[frame_idx].this_val
        }
    }

    fn set_upvalue_cell(&mut self, cell: UpvalueId, val: JsValue) {
        self.heap.write_barrier(val);
        self.heap.upvalues.get_mut(cell.0).state = UpvalueState::Closed(val);
    }

    fn set_frame_this(&mut self, frame_idx: usize, val: JsValue) {
        self.frames[frame_idx].this_val = val;
        if let Some(cell) = self.frames[frame_idx].this_cell {
            self.set_upvalue_cell(cell, val);
        }
    }

    fn alloc_this_cell(&mut self, initial: JsValue) -> UpvalueId {
        self.heap.alloc_upvalue(UpvalueState::Closed(initial))
    }

    fn alloc_super_init_cell(&mut self) -> UpvalueId {
        self.heap
            .alloc_upvalue(UpvalueState::Closed(JsValue::FALSE))
    }

    fn super_is_initialized(&self, cell: Option<UpvalueId>) -> bool {
        cell.is_some_and(|cell| self.upvalue_value(cell).as_bool() == Some(true))
    }

    fn set_super_initialized(&mut self, cell: Option<UpvalueId>) {
        if let Some(cell) = cell {
            self.heap.upvalues.get_mut(cell.0).state = UpvalueState::Closed(JsValue::TRUE);
        }
    }

    fn resolve_arrow_this(&self, func_id: FunctionId) -> (JsValue, Option<UpvalueId>) {
        match self.heap.functions.get(func_id.0).lexical_this {
            Some(LexicalThis::Value(v)) => (v, None),
            Some(LexicalThis::Cell(cell)) => (self.upvalue_value(cell), Some(cell)),
            None => (JsValue::UNDEFINED, None),
        }
    }

    fn start_generator_call(
        &mut self,
        proto_id: u32,
        func_val: JsValue,
        fn_realm: RealmId,
        actual_this: JsValue,
        upvalues: Vec<UpvalueId>,
        args: &[JsValue],
    ) -> Result<JsValue, VmError> {
        let (max_regs, param_count) = {
            let proto = &self.heap.protos[proto_id as usize];
            (proto.max_regs as usize, proto.param_count as usize)
        };
        if self.frames.len() >= self.max_call_stack_depth {
            return Err(VmError::RangeError(
                "Maximum call stack size exceeded".into(),
            ));
        }
        let reg_base = self.regs.len();
        self.regs.resize(reg_base + max_regs, JsValue::UNDEFINED);
        let copy_count = param_count.min(args.len()).min(max_regs);
        self.regs[reg_base..reg_base + copy_count].copy_from_slice(&args[..copy_count]);
        let target_depth = self.frames.len();
        self.frames.push(CallFrame {
            proto_id,
            func_val,
            realm: fn_realm,
            pc: 0,
            reg_base,
            max_regs,
            ret_reg: 0,
            this_val: actual_this,
            new_target: JsValue::UNDEFINED,
            upvalues,
            raw_args: args.to_vec(),
            async_promise: None,
            active_generator: None,
            is_top: true,
            is_construct: false,
            is_super_construct: false,
            module_ns: None,
            module_entry_initial: false,
            this_cell: None,
            super_init_cell: None,
            super_bind_throws: false,
            this_placeholder_cell: None,
        });
        let res = self.run_loop(target_depth);
        if res.is_err() {
            self.close_upvalues_from(reg_base);
            self.regs.truncate(reg_base);
            while self.frames.len() > target_depth {
                self.frames.pop();
            }
        }
        res
    }

    pub(crate) fn construct_value(
        &mut self,
        realm: RealmId,
        callee: JsValue,
        args: &[JsValue],
    ) -> Result<JsValue, VmError> {
        self.construct_value_with_new_target(realm, callee, args, callee)
    }

    pub(crate) fn construct_value_with_new_target(
        &mut self,
        realm: RealmId,
        callee: JsValue,
        args: &[JsValue],
        new_target: JsValue,
    ) -> Result<JsValue, VmError> {
        if !self.is_realm_alive(realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        if !self.is_constructor_value(callee) {
            return Err(VmError::TypeError("value is not a constructor".into()));
        }
        if !self.is_constructor_value(new_target) {
            return Err(VmError::TypeError("new.target is not a constructor".into()));
        }
        if let Some(host_id) = callee.as_host_object() {
            return self.host_construct_object(realm, host_id, args, new_target);
        }
        if let Some(nf_id) = callee.as_native_fn() {
            let Some(entry) = self.heap.native_fn(nf_id) else {
                return Err(VmError::TypeError("value is not a constructor".into()));
            };
            if let NativeKind::Bound {
                target, bound_args, ..
            } = entry.kind.clone()
            {
                let mut combined = bound_args;
                combined.extend_from_slice(args);
                let effective_new_target = if new_target == callee {
                    target
                } else {
                    new_target
                };
                return self.construct_value_with_new_target(
                    realm,
                    target,
                    &combined,
                    effective_new_target,
                );
            }
            if !entry.is_constructor {
                return Err(VmError::TypeError("value is not a constructor".into()));
            }
            let root_mark = self.push_root(callee);
            for &arg in args {
                self.push_root(arg);
            }
            let outcome =
                self.call_native(nf_id, realm, JsValue::UNDEFINED, args, true, new_target);
            self.pop_roots(root_mark);
            return outcome;
        }
        if let Some(obj_id) = callee.as_object() {
            if crate::builtins::proxy_reflect::get_proxy(self, obj_id).is_some() {
                return crate::builtins::proxy_reflect::proxy_construct_with_new_target(
                    self, realm, obj_id, args, new_target,
                );
            }
        }
        let Some(fn_id) = callee.as_function() else {
            return Err(VmError::TypeError("value is not a constructor".into()));
        };
        let (proto_id, upvalues, fn_realm, is_constructor, is_derived_constructor) = {
            let f = self.heap.functions.get(fn_id.0);
            let proto_id = f.proto_id;
            let is_derived_constructor = self.heap.protos[proto_id as usize].is_derived_constructor;
            (
                proto_id,
                f.upvalues.clone(),
                f.realm,
                f.is_constructor,
                is_derived_constructor,
            )
        };
        if !is_constructor {
            return Err(VmError::TypeError("value is not a constructor".into()));
        }
        if !self.is_realm_alive(fn_realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        let (max_regs, param_count, is_generator) = {
            let p = &self.heap.protos[proto_id as usize];
            (p.max_regs as usize, p.param_count as usize, p.is_generator)
        };
        if is_generator {
            return Err(VmError::TypeError("value is not a constructor".into()));
        }
        let root_mark = self.push_root(callee);
        self.push_root(new_target);
        for &arg in args {
            self.push_root(arg);
        }
        let default_proto = self.realms[realm.0 as usize].object_proto;
        let proto_obj = match self.prototype_from_constructor(realm, new_target, default_proto) {
            Ok(proto) => proto,
            Err(err) => {
                self.pop_roots(root_mark);
                return Err(err);
            }
        };
        let actual_this = JsValue::from_object(self.heap.alloc_object(Some(proto_obj)));
        self.push_root(actual_this);
        let (frame_this, this_cell, super_init_cell, this_placeholder_cell) =
            if is_derived_constructor {
                (
                    JsValue::TDZ,
                    Some(self.alloc_this_cell(JsValue::TDZ)),
                    Some(self.alloc_super_init_cell()),
                    Some(self.alloc_this_cell(actual_this)),
                )
            } else {
                (actual_this, None, None, None)
            };
        if self.frames.len() >= self.max_call_stack_depth {
            self.pop_roots(root_mark);
            return Err(VmError::RangeError(
                "Maximum call stack size exceeded".into(),
            ));
        }
        let reg_base = self.regs.len();
        self.regs.resize(reg_base + max_regs, JsValue::UNDEFINED);
        let copy_count = param_count.min(args.len()).min(max_regs);
        self.regs[reg_base..reg_base + copy_count].copy_from_slice(&args[..copy_count]);
        let target_depth = self.frames.len();
        self.frames.push(CallFrame {
            proto_id,
            func_val: callee,
            realm: fn_realm,
            pc: 0,
            reg_base,
            max_regs,
            ret_reg: 0,
            this_val: frame_this,
            new_target,
            upvalues,
            raw_args: args.to_vec(),
            async_promise: None,
            active_generator: None,
            is_top: true,
            is_construct: true,
            is_super_construct: false,
            module_ns: None,
            module_entry_initial: false,
            this_cell,
            super_init_cell,
            super_bind_throws: false,
            this_placeholder_cell,
        });
        self.pop_roots(root_mark);
        let res = self.run_loop(target_depth);
        if res.is_err() {
            self.close_upvalues_from(reg_base);
            self.regs.truncate(reg_base);
            while self.frames.len() > target_depth {
                self.frames.pop();
            }
        }
        res
    }

    pub fn call_value(
        &mut self,
        realm: RealmId,
        callee: JsValue,
        this_val: JsValue,
        args: &[JsValue],
    ) -> Result<JsValue, VmError> {
        if !self.is_realm_alive(realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        if let Some(host_id) = callee.as_host_object() {
            return self.host_call_object(realm, host_id, this_val, args);
        }
        if let Some(nf_id) = callee.as_native_fn() {
            return self.call_native(nf_id, realm, this_val, args, false, JsValue::UNDEFINED);
        }
        if let Some(obj_id) = callee.as_object() {
            if crate::builtins::proxy_reflect::get_proxy(self, obj_id).is_some() {
                return crate::builtins::proxy_reflect::proxy_apply(
                    self, realm, obj_id, this_val, args,
                );
            }
        }
        let Some(fn_id) = callee.as_function() else {
            return Err(VmError::TypeError("value is not callable".into()));
        };
        let (
            proto_id,
            upvalues,
            fn_realm,
            lexical_new_target,
            lexical_super_init,
            lexical_this_placeholder,
        ) = {
            let js_fn = self.heap.functions.get(fn_id.0);
            (
                js_fn.proto_id,
                js_fn.upvalues.clone(),
                js_fn.realm,
                js_fn.lexical_new_target,
                js_fn.lexical_super_init,
                js_fn.lexical_this_placeholder,
            )
        };
        if !self.is_realm_alive(fn_realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        let (max_regs, param_count, is_async, is_generator, is_arrow, is_strict) = {
            let proto = &self.heap.protos[proto_id as usize];
            (
                proto.max_regs as usize,
                proto.param_count as usize,
                proto.is_async,
                proto.is_generator,
                proto.is_arrow,
                proto.is_strict,
            )
        };
        let (actual_this, this_cell, new_target, super_init_cell, this_placeholder_cell) =
            if is_arrow {
                let (this_value, cell) = self.resolve_arrow_this(fn_id);
                (
                    this_value,
                    cell,
                    lexical_new_target,
                    lexical_super_init,
                    lexical_this_placeholder,
                )
            } else {
                (
                    self.coerce_call_this(fn_realm, this_val, is_strict),
                    None,
                    JsValue::UNDEFINED,
                    None,
                    None,
                )
            };

        if is_generator {
            let _ = (max_regs, param_count, is_async);
            return self.start_generator_call(
                proto_id,
                callee,
                fn_realm,
                actual_this,
                upvalues,
                args,
            );
        }

        let async_promise = if is_async {
            Some(alloc_promise(self, fn_realm))
        } else {
            None
        };

        if self.frames.len() >= self.max_call_stack_depth {
            return Err(VmError::RangeError(
                "Maximum call stack size exceeded".into(),
            ));
        }

        let reg_base = self.regs.len();
        self.regs.resize(reg_base + max_regs, JsValue::UNDEFINED);
        let copy_count = param_count.min(args.len()).min(max_regs);
        self.regs[reg_base..reg_base + copy_count].copy_from_slice(&args[..copy_count]);

        let target_depth = self.frames.len();
        self.frames.push(CallFrame {
            proto_id,
            func_val: callee,
            realm: fn_realm,
            pc: 0,
            reg_base,
            max_regs,
            ret_reg: 0,
            this_val: actual_this,
            new_target,
            upvalues,
            raw_args: args.to_vec(),
            async_promise,
            active_generator: None,
            is_top: true,
            is_construct: false,
            is_super_construct: false,
            module_ns: None,
            module_entry_initial: false,
            this_cell,
            super_init_cell,
            super_bind_throws: false,
            this_placeholder_cell,
        });
        let res = self.run_loop(target_depth);
        if let Some(p) = async_promise {
            match res {
                Ok(_) => return Ok(JsValue::from_object(p)),
                Err(err) => {
                    self.close_upvalues_from(reg_base);
                    self.regs.truncate(reg_base);
                    while self.frames.len() > target_depth {
                        self.frames.pop();
                    }
                    match err {
                        VmError::Interrupted | VmError::OutOfMemory => return Err(err),
                        other => {
                            let reason = self.vm_error_to_thrown(fn_realm, other)?;
                            reject_promise(self, p, reason);
                            return Ok(JsValue::from_object(p));
                        }
                    }
                }
            }
        }
        if res.is_err() {
            self.close_upvalues_from(reg_base);
            self.regs.truncate(reg_base);
            while self.frames.len() > target_depth {
                self.frames.pop();
            }
        }
        res
    }

    fn call_native(
        &mut self,
        nf_id: NativeFnId,
        realm: RealmId,
        this_val: JsValue,
        args: &[JsValue],
        is_construct: bool,
        new_target: JsValue,
    ) -> Result<JsValue, VmError> {
        let Some(entry) = self.heap.native_fn(nf_id) else {
            return Err(VmError::TypeError(
                "native function is no longer alive".into(),
            ));
        };
        let kind = entry.kind.clone();
        let is_string_ctor = is_construct
            && entry.is_constructor
            && entry.name == AtomId::STRING
            && matches!(&kind, NativeKind::Plain(_));
        let is_array_ctor = entry.is_constructor
            && entry.name == AtomId::ARRAY
            && matches!(&kind, NativeKind::Plain(_));
        let collection_extra = if !is_construct && self.heap.max_heap_bytes.is_some() {
            if let Some(obj_id) = this_val.as_object() {
                let ex = self.heap.objects.get(obj_id.0).exotic;
                if ex != ObjectRecord::NO_EXOTIC {
                    let method_name = self.atoms.get(entry.name);
                    match self.heap.exotics.get(ex) {
                        ExoticData::Map(map) if method_name == "set" => {
                            let key = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                            if map.entries.iter().any(|(k, _)| self.strict_eq(*k, key)) {
                                None
                            } else {
                                Some(Self::MAP_ENTRY_HEAP_BYTES)
                            }
                        }
                        ExoticData::Set(set) if method_name == "add" => {
                            let value = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                            if set.values.iter().any(|v| self.strict_eq(*v, value)) {
                                None
                            } else {
                                Some(Self::SET_ENTRY_HEAP_BYTES)
                            }
                        }
                        _ => None,
                    }
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        let root = self.push_root(JsValue::from_native_fn(nf_id));
        self.push_root(new_target);
        if let Some(extra) = collection_extra {
            if let Err(err) = self.ensure_heap_bytes(extra) {
                self.pop_roots(root);
                return Err(err);
            }
        }
        let previous_construct = self.native_call_is_construct;
        let previous_new_target = self.native_new_target;
        self.native_call_is_construct = is_construct;
        self.native_new_target = if is_construct {
            new_target
        } else {
            JsValue::UNDEFINED
        };
        let result = if is_string_ctor {
            self.construct_string_wrapper(realm, args)
        } else {
            let out = self.call_native_kind(kind, realm, this_val, args);
            if is_array_ctor && args.len() == 1 && args[0].is_number() {
                match out {
                    Ok(value) => {
                        if let Some(arr_id) = value.as_array() {
                            let arr = self.heap.arrays.get_mut(arr_id.0);
                            arr.holes = vec![true; arr.elements.len()];
                        }
                        Ok(value)
                    }
                    Err(err) => Err(err),
                }
            } else {
                out
            }
        };
        let result = match result {
            Ok(value) if self.heap.max_heap_bytes.is_some() => {
                let value_root = self.push_root(value);
                let check = self.ensure_heap_bytes(0);
                self.pop_roots(value_root);
                match check {
                    Ok(()) => Ok(value),
                    Err(err) => Err(err),
                }
            }
            other => other,
        };
        self.native_call_is_construct = previous_construct;
        self.native_new_target = previous_new_target;
        self.pop_roots(root);
        result
    }

    pub(crate) fn construct_string_wrapper(
        &mut self,
        realm: RealmId,
        args: &[JsValue],
    ) -> Result<JsValue, VmError> {
        let prim = if let Some(&first) = args.first() {
            if Self::is_object_like(first) {
                self.to_primitive(realm, first, "string")?
            } else {
                first
            }
        } else {
            JsValue::EMPTY_STR
        };
        if prim.is_symbol() {
            return Err(VmError::TypeError(
                "Cannot convert a Symbol value to a string".into(),
            ));
        }
        let string_val = if prim.is_string() {
            prim
        } else {
            let text = self.format_value(prim);
            self.alloc_string_value(&text)
        };
        let root = self.push_root(string_val);
        let str_proto = self.realms[realm.0 as usize].string_proto;
        let obj = self.heap.alloc_object(Some(str_proto));
        let obj_val = JsValue::from_object(obj);
        self.push_root(obj_val);
        self.heap.set_own_property_with_flags(
            obj,
            self.string_object_atom.into(),
            string_val,
            PropertyFlags(0),
        );
        self.pop_roots(root);
        Ok(obj_val)
    }

    pub(crate) fn is_native_construct_call(&self) -> bool {
        self.native_call_is_construct
    }

    pub(crate) fn native_new_target(&self) -> JsValue {
        self.native_new_target
    }

    pub fn is_callable_value(&self, val: JsValue) -> bool {
        let mut current = val;
        loop {
            if current.is_function() {
                return true;
            }
            if let Some(host_id) = current.as_host_object() {
                return self.host_is_callable(host_id);
            }
            let Some(obj_id) = current.as_object() else {
                return false;
            };
            let Some((target, _, _)) = crate::builtins::proxy_reflect::get_proxy(self, obj_id)
            else {
                return false;
            };
            current = target;
        }
    }

    fn call_native_kind(
        &mut self,
        kind: NativeKind,
        realm: RealmId,
        this_val: JsValue,
        args: &[JsValue],
    ) -> Result<JsValue, VmError> {
        match kind {
            NativeKind::Plain(func) => func(self, realm, this_val, args),
            NativeKind::PromiseSettler {
                promise,
                is_reject,
                guard,
            } => {
                let guard_taken = self
                    .heap
                    .get_property(guard, AtomId::VALUE)
                    .as_bool()
                    .unwrap_or(false);
                if guard_taken {
                    return Ok(JsValue::UNDEFINED);
                }
                self.heap
                    .set_own_property(guard, AtomId::VALUE, JsValue::TRUE);
                let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                if is_reject {
                    reject_promise(self, promise, val);
                } else {
                    resolve_promise(self, promise, val)?;
                }
                Ok(JsValue::UNDEFINED)
            }
            NativeKind::PromiseAllStep {
                results,
                remaining,
                resolve,
                index,
                guard,
            } => {
                if self
                    .heap
                    .get_property(guard, AtomId::VALUE)
                    .as_bool()
                    .unwrap_or(false)
                {
                    return Ok(JsValue::UNDEFINED);
                }
                self.heap
                    .set_own_property(guard, AtomId::VALUE, JsValue::TRUE);
                let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                self.heap.write_barrier(val);
                let elements = &mut self.heap.arrays.get_mut(results.0).elements;
                if elements.len() <= index {
                    elements.resize(index + 1, JsValue::UNDEFINED);
                }
                elements[index] = val;
                let left = self
                    .heap
                    .get_property(remaining, AtomId::VALUE)
                    .as_int32()
                    .unwrap_or(1)
                    - 1;
                self.heap
                    .set_own_property(remaining, AtomId::VALUE, JsValue::from_int32(left));
                if left == 0 {
                    let arr = JsValue::from_array(results);
                    let root = self.push_root(arr);
                    let outcome = self.call_value(realm, resolve, JsValue::UNDEFINED, &[arr]);
                    self.pop_roots(root);
                    outcome?;
                }
                Ok(JsValue::UNDEFINED)
            }
            NativeKind::PromiseAllSettledStep {
                results,
                remaining,
                resolve,
                index,
                is_reject,
                guard,
            } => {
                if self
                    .heap
                    .get_property(guard, AtomId::VALUE)
                    .as_bool()
                    .unwrap_or(false)
                {
                    return Ok(JsValue::UNDEFINED);
                }
                self.heap
                    .set_own_property(guard, AtomId::VALUE, JsValue::TRUE);
                let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                let root = self.push_root(val);
                let obj_proto = self.realms[realm.0 as usize].object_proto;
                let entry = self.heap.alloc_object(Some(obj_proto));
                let entry_val = JsValue::from_object(entry);
                self.push_root(entry_val);
                let status_atom = self.atoms.intern("status");
                if is_reject {
                    let status_val = self.alloc_string_value("rejected");
                    let reason_atom = self.atoms.intern("reason");
                    self.heap.set_own_property(entry, status_atom, status_val);
                    self.heap.set_own_property(entry, reason_atom, val);
                } else {
                    let status_val = self.alloc_string_value("fulfilled");
                    self.heap.set_own_property(entry, status_atom, status_val);
                    self.heap.set_own_property(entry, AtomId::VALUE, val);
                }
                self.heap.write_barrier(entry_val);
                let elements = &mut self.heap.arrays.get_mut(results.0).elements;
                if elements.len() <= index {
                    elements.resize(index + 1, JsValue::UNDEFINED);
                }
                elements[index] = entry_val;
                let left = self
                    .heap
                    .get_property(remaining, AtomId::VALUE)
                    .as_int32()
                    .unwrap_or(1)
                    - 1;
                self.heap
                    .set_own_property(remaining, AtomId::VALUE, JsValue::from_int32(left));
                let outcome = if left == 0 {
                    let arr = JsValue::from_array(results);
                    let arr_root = self.push_root(arr);
                    let call = self.call_value(realm, resolve, JsValue::UNDEFINED, &[arr]);
                    self.pop_roots(arr_root);
                    call.map(|_| ())
                } else {
                    Ok(())
                };
                self.pop_roots(root);
                outcome?;
                Ok(JsValue::UNDEFINED)
            }
            NativeKind::PromiseAnyRejectStep {
                errors,
                remaining,
                index,
                reject,
                guard,
            } => {
                if self
                    .heap
                    .get_property(guard, AtomId::VALUE)
                    .as_bool()
                    .unwrap_or(false)
                {
                    return Ok(JsValue::UNDEFINED);
                }
                self.heap
                    .set_own_property(guard, AtomId::VALUE, JsValue::TRUE);
                let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                self.heap.write_barrier(val);
                let elements = &mut self.heap.arrays.get_mut(errors.0).elements;
                if elements.len() <= index {
                    elements.resize(index + 1, JsValue::UNDEFINED);
                }
                elements[index] = val;
                let left = self
                    .heap
                    .get_property(remaining, AtomId::VALUE)
                    .as_int32()
                    .unwrap_or(1)
                    - 1;
                self.heap
                    .set_own_property(remaining, AtomId::VALUE, JsValue::from_int32(left));
                if left == 0 {
                    let errs = self.heap.arrays.get(errors.0).elements.clone();
                    let agg = crate::builtins::error::make_aggregate_error(
                        self,
                        realm,
                        errs,
                        "All promises were rejected",
                    );
                    let agg_root = self.push_root(agg);
                    let outcome = self.call_value(realm, reject, JsValue::UNDEFINED, &[agg]);
                    self.pop_roots(agg_root);
                    outcome?;
                }
                Ok(JsValue::UNDEFINED)
            }
            NativeKind::PromiseFinallyClosure {
                callback,
                ctor,
                is_reject,
            } => {
                let original = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                let result = self.call_value(realm, callback, JsValue::UNDEFINED, &[])?;
                let promise = crate::builtins::promise::promise_resolve_with_constructor(
                    self, realm, ctor, result,
                )?;
                let promise_root = self.push_root(promise);
                let then_fn = match self.get_value_prop_with_getter_key(
                    realm,
                    promise,
                    AtomId::THEN.into(),
                ) {
                    Ok(v) => v,
                    Err(err) => {
                        self.pop_roots(promise_root);
                        return Err(err);
                    }
                };
                if !self.is_callable_value(then_fn) {
                    self.pop_roots(promise_root);
                    return Err(VmError::TypeError("Promise then is not callable".into()));
                }
                self.push_root(then_fn);
                let thunk = self.alloc_promise_finally_value(original, is_reject);
                self.push_root(thunk);
                let outcome = self.call_value(realm, then_fn, promise, &[thunk]);
                self.pop_roots(promise_root);
                outcome
            }
            NativeKind::PromiseFinallyValue { value, is_reject } => {
                if is_reject {
                    Err(VmError::Throw(value))
                } else {
                    Ok(value)
                }
            }
            NativeKind::PromiseCapabilityExecutor { holder } => {
                let resolve_atom = self.atoms.intern("\0promise_cap_resolve");
                let reject_atom = self.atoms.intern("\0promise_cap_reject");
                let cur_resolve = self.heap.get_property(holder, resolve_atom);
                let cur_reject = self.heap.get_property(holder, reject_atom);
                if !cur_resolve.is_undefined() || !cur_reject.is_undefined() {
                    return Err(VmError::TypeError(
                        "Promise capability executor already invoked".into(),
                    ));
                }
                let resolve = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                let reject = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
                self.heap.set_own_property(holder, resolve_atom, resolve);
                self.heap.set_own_property(holder, reject_atom, reject);
                Ok(JsValue::UNDEFINED)
            }
            NativeKind::Bound {
                target,
                bound_this,
                bound_args,
            } => {
                let mut combined = Vec::with_capacity(bound_args.len() + args.len());
                combined.extend_from_slice(&bound_args);
                combined.extend_from_slice(args);
                self.call_value(realm, target, bound_this, &combined)
            }
            NativeKind::ModuleImportFulfill { promise } => {
                let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                fulfill_promise(self, promise, val);
                Ok(JsValue::UNDEFINED)
            }
            NativeKind::ReturnCompletion { .. } => Err(VmError::TypeError(
                "internal return completion is not callable".into(),
            )),
            NativeKind::AsyncFromSyncOnFulfill { done } => {
                let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                Ok(crate::builtins::generator::make_iter_result(
                    self, realm, val, done,
                ))
            }
            NativeKind::AsyncFromSyncOnReject { iterator, close } => {
                if close {
                    let _ = self.close_iterator(realm, iterator);
                }
                let error = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                Err(VmError::Throw(error))
            }
            NativeKind::EvalBindingGet { uv, is_cell, name } => {
                self.eval_binding_get(uv, is_cell, name)
            }
            NativeKind::EvalBindingSet {
                uv,
                is_cell,
                is_const,
                is_function_name,
                name,
            } => {
                let value = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                self.eval_binding_set(realm, uv, is_cell, is_const, is_function_name, name, value)?;
                Ok(JsValue::UNDEFINED)
            }
        }
    }

    pub fn vm_error_to_thrown_public(
        &mut self,
        realm: RealmId,
        err: VmError,
    ) -> Result<JsValue, VmError> {
        self.vm_error_to_thrown(realm, err)
    }

    #[inline]
    pub fn gc_safepoint(&mut self) -> Result<(), VmError> {
        if self.heap.stress_gc || self.heap.allocs_since_gc >= self.heap.gc_threshold {
            self.collect_garbage();
        }
        if let Some(limit) = self.heap.max_heap_objects {
            if self.heap.total_live_allocations() >= limit {
                self.collect_garbage();
                if self.heap.total_live_allocations() >= limit {
                    return Err(VmError::OutOfMemory);
                }
            }
        }
        if let Some(byte_limit) = self.heap.max_heap_bytes {
            if self.approx_heap_bytes() >= byte_limit {
                self.collect_garbage();
                if self.approx_heap_bytes() >= byte_limit {
                    return Err(VmError::OutOfMemory);
                }
            }
        }
        Ok(())
    }

    pub fn collect_garbage(&mut self) {
        while !self.gc_step(usize::MAX) {}
    }

    /// Advances incremental Tri-Color Mark & Sweep GC by up to `work_budget` nodes.
    /// Returns `true` when a full GC cycle completes and returns to `Idle`.
    pub fn gc_step(&mut self, work_budget: usize) -> bool {
        let phase = std::mem::take(&mut self.gc_phase);
        match phase {
            GcPhase::Idle => {
                let mut tracer = Tracer::new();
                self.scan_roots(&mut tracer);
                self.heap.incremental_active = true;
                self.heap.barrier_buffer.clear();
                self.gc_phase = GcPhase::Marking(tracer);
                if work_budget == 0 {
                    return false;
                }
                self.gc_step(work_budget)
            }
            GcPhase::Marking(mut tracer) => {
                let barriers = std::mem::take(&mut self.heap.barrier_buffer);
                for v in barriers {
                    tracer.mark_value(v);
                }
                let budget = work_budget.max(1);
                let mut done = 0usize;
                while done < budget {
                    let Some(node) = tracer.gray_stack.pop() else {
                        break;
                    };
                    self.trace_one_node(node, &mut tracer);
                    done += 1;
                }
                let post_barriers = std::mem::take(&mut self.heap.barrier_buffer);
                for v in post_barriers {
                    tracer.mark_value(v);
                }
                if tracer.gray_stack.is_empty() {
                    self.scan_roots(&mut tracer);
                    while let Some(node) = tracer.gray_stack.pop() {
                        self.trace_one_node(node, &mut tracer);
                    }
                    self.mark_ephemerons(&mut tracer);
                    self.gc_phase = GcPhase::Sweeping(SweepState::default());
                } else {
                    self.gc_phase = GcPhase::Marking(tracer);
                }
                false
            }
            GcPhase::Sweeping(mut state) => {
                if !state.started {
                    let mut tracer = Tracer::new();
                    let barriers = std::mem::take(&mut self.heap.barrier_buffer);
                    for v in barriers {
                        tracer.mark_value(v);
                    }
                    self.scan_roots(&mut tracer);
                    while let Some(node) = tracer.gray_stack.pop() {
                        self.trace_one_node(node, &mut tracer);
                    }
                    self.mark_ephemerons(&mut tracer);
                    self.prune_weak_containers();
                    self.heap.begin_sweep_all();
                    state.started = true;
                }
                let budget = work_budget.max(1);
                let mut used = 0usize;
                while used < budget && state.arena < SWEEP_ARENA_COUNT {
                    let remaining = budget - used;
                    let arena = state.arena;
                    let cursor = &mut state.cursor;
                    let (scanned, done) = match arena {
                        0 => self.heap.objects.sweep_white_prefix(cursor, remaining),
                        1 => self.heap.prop_slots.sweep_white_prefix(cursor, remaining),
                        2 => self.heap.accessors.sweep_white_prefix(cursor, remaining),
                        3 => self.heap.exotics.sweep_white_prefix(cursor, remaining),
                        4 => self.heap.async_frames.sweep_white_prefix(cursor, remaining),
                        5 => self.heap.buffers.sweep_white_prefix(cursor, remaining),
                        6 => self.heap.arrays.sweep_white_prefix(cursor, remaining),
                        7 => self.heap.functions.sweep_white_prefix(cursor, remaining),
                        8 => self.heap.upvalues.sweep_white_prefix(cursor, remaining),
                        9 => self.heap.strings.sweep_white_prefix(cursor, remaining),
                        10 => self.heap.bigints.sweep_white_prefix(cursor, remaining),
                        11 => self.heap.host_objects.sweep_white_prefix(cursor, remaining),
                        12 => self.heap.native_fns.sweep_prefix(cursor, remaining),
                        _ => self.heap.symbols.sweep_white_prefix(cursor, remaining),
                    };
                    used = used.saturating_add(scanned);
                    if done {
                        state.arena += 1;
                        state.cursor = 0;
                    } else if scanned == 0 {
                        break;
                    }
                }
                if state.arena >= SWEEP_ARENA_COUNT {
                    self.heap.finish_sweep_all();
                    self.heap.incremental_active = false;
                    self.heap.barrier_buffer.clear();
                    self.heap.gc_collections += 1;
                    self.heap.allocs_since_gc = 0;
                    self.heap.gc_threshold = (self.heap.total_live_allocations() * 2).max(2048);
                    self.gc_phase = GcPhase::Idle;
                    true
                } else {
                    self.gc_phase = GcPhase::Sweeping(state);
                    false
                }
            }
        }
    }

    fn scan_roots(&self, tracer: &mut Tracer) {
        for frame in &self.frames {
            let end = (frame.reg_base + frame.max_regs).min(self.regs.len());
            for &val in &self.regs[frame.reg_base..end] {
                tracer.mark_value(val);
            }
            tracer.mark_value(frame.func_val);
            tracer.mark_value(frame.this_val);
            tracer.mark_value(frame.new_target);
            if let Some(cell) = frame.this_cell {
                tracer.mark_upvalue(cell);
            }
            if let Some(cell) = frame.super_init_cell {
                tracer.mark_upvalue(cell);
            }
            if let Some(cell) = frame.this_placeholder_cell {
                tracer.mark_upvalue(cell);
            }
            for &uv in &frame.upvalues {
                tracer.mark_upvalue(uv);
            }
            for &arg in &frame.raw_args {
                tracer.mark_value(arg);
            }
            if let Some(p) = frame.async_promise {
                tracer.mark_object(p);
            }
            if let Some(g) = frame.active_generator {
                tracer.mark_object(g);
            }
            if let Some(ns) = frame.module_ns {
                tracer.mark_object(ns);
            }
        }

        for &(_, uv) in &self.open_upvalues {
            tracer.mark_upvalue(uv);
        }

        for &val in &self.roots {
            tracer.mark_value(val);
        }
        tracer.mark_value(self.native_new_target);

        for &(_, exports_obj, meta_obj) in &self.module_stack {
            tracer.mark_object(exports_obj);
            tracer.mark_object(meta_obj);
        }

        for realm in &self.realms {
            if realm.destroyed {
                continue;
            }
            tracer.mark_object(realm.object_proto);
            tracer.mark_object(realm.array_proto);
            tracer.mark_object(realm.string_proto);
            tracer.mark_object(realm.number_proto);
            tracer.mark_object(realm.boolean_proto);
            tracer.mark_object(realm.symbol_proto);
            tracer.mark_object(realm.bigint_proto);
            tracer.mark_object(realm.function_proto);
            tracer.mark_object(realm.generator_proto);
            tracer.mark_object(realm.async_iterator_proto);
            tracer.mark_object(realm.async_generator_proto);
            tracer.mark_object(realm.async_from_sync_iterator_proto);
            tracer.mark_object(realm.date_proto);
            tracer.mark_object(realm.promise_proto);
            tracer.mark_object(realm.regexp_proto);
            tracer.mark_object(realm.map_proto);
            tracer.mark_object(realm.set_proto);
            tracer.mark_object(realm.weak_map_proto);
            tracer.mark_object(realm.weak_set_proto);
            tracer.mark_object(realm.weak_ref_proto);
            tracer.mark_object(realm.finalization_registry_proto);
            tracer.mark_object(realm.array_buffer_proto);
            tracer.mark_object(realm.shared_array_buffer_proto);
            tracer.mark_object(realm.typed_array_proto);
            for proto in realm.typed_array_protos {
                tracer.mark_object(proto);
            }
            tracer.mark_object(realm.data_view_proto);
            tracer.mark_object(realm.error_proto);
            tracer.mark_object(realm.type_error_proto);
            tracer.mark_object(realm.reference_error_proto);
            tracer.mark_object(realm.syntax_error_proto);
            tracer.mark_object(realm.range_error_proto);
            tracer.mark_object(realm.uri_error_proto);
            tracer.mark_object(realm.eval_error_proto);
            tracer.mark_object(realm.aggregate_error_proto);
            tracer.mark_object(realm.global_object);
            for binding in realm.global_lexicals.values() {
                tracer.mark_value(binding.value);
            }
            tracer.mark_value(realm.promise_rejection_tracker);
            tracer.mark_value(realm.promise_ctor);
            for &mod_obj in realm.module_cache.values() {
                tracer.mark_object(mod_obj);
            }
            for record in realm.module_records.values() {
                tracer.mark_object(record.namespace);
                tracer.mark_object(record.import_meta);
                if let Some(p) = record.eval_promise {
                    tracer.mark_object(p);
                }
                for entry in record.exports.values() {
                    match entry {
                        ModuleExportEntry::Local { cell } => {
                            tracer.mark_object(*cell);
                        }
                        ModuleExportEntry::Specifier { .. } | ModuleExportEntry::Ambiguous => {}
                    }
                }
                for &target in record.imports_by_spec.values() {
                    tracer.mark_object(target);
                }
                for &cell in record.resolved_exports.values() {
                    tracer.mark_object(cell);
                }
            }
            for (&cell, mirrors) in &realm.cell_exports {
                tracer.mark_object(cell);
                for &(namespace, _) in mirrors {
                    tracer.mark_object(namespace);
                }
            }
        }

        // Well-known symbols are fixed roots; `Symbol.for` registry entries stay
        // alive until the runtime itself is dropped. Ordinary symbols are only
        // marked through values, live object shapes and other roots below.
        for id in 0..=SymbolId::UNSCOPABLES.0 {
            tracer.mark_symbol(SymbolId(id));
        }
        for id in self.heap.symbols.iter_live_ids() {
            if self.heap.symbols.get(id).registry_key.is_some() {
                tracer.mark_symbol(SymbolId(id));
            }
        }

        for &callback in self.scheduled_tasks.values() {
            tracer.mark_value(callback);
        }

        for job in self.microtasks.iter() {
            match job {
                MicrotaskJob::Call(v) => tracer.mark_value(*v),
                MicrotaskJob::PromiseReaction {
                    on_fulfill,
                    on_reject,
                    target,
                    cap_resolve,
                    cap_reject,
                    settled_val,
                    ..
                } => {
                    tracer.mark_value(*on_fulfill);
                    tracer.mark_value(*on_reject);
                    tracer.mark_value(*cap_resolve);
                    tracer.mark_value(*cap_reject);
                    if let Some(t) = target {
                        tracer.mark_object(*t);
                    }
                    tracer.mark_value(*settled_val);
                }
                MicrotaskJob::PromiseThenable {
                    promise,
                    thenable,
                    then_fn,
                } => {
                    tracer.mark_object(*promise);
                    tracer.mark_value(*thenable);
                    tracer.mark_value(*then_fn);
                }
                MicrotaskJob::ResumeAsync {
                    frame_id,
                    settled_val,
                    ..
                } => {
                    tracer.mark_async_frame(*frame_id);
                    tracer.mark_value(*settled_val);
                }
                MicrotaskJob::FinalizationRegistryCleanup {
                    callback,
                    held_value,
                } => {
                    tracer.mark_value(*callback);
                    tracer.mark_value(*held_value);
                }
            }
        }
    }

    fn trace_one_node(&mut self, node: GcNode, tracer: &mut Tracer) {
        match node {
            GcNode::Object(id) => {
                if !self.heap.objects.is_live(id.0)
                    || self.heap.objects.color(id.0) != MarkColor::White
                {
                    return;
                }
                self.heap.objects.set_color(id.0, MarkColor::Black);
                let rec = *self.heap.objects.get(id.0);
                self.heap
                    .prop_slots
                    .set_color(rec.slots.0, MarkColor::Black);
                if rec.exotic != ObjectRecord::NO_EXOTIC {
                    tracer.mark_exotic(ExoticId(rec.exotic));
                }
                let shape = self.heap.shapes.get(rec.shape);
                if let Some(proto) = shape.prototype {
                    tracer.mark_object(proto);
                }
                for entry in &shape.entries {
                    if let PropKey::Symbol(sym) = entry.key {
                        tracer.mark_symbol(sym);
                    }
                }
                let slots = self.heap.prop_slots.get(rec.slots.0);
                for &val in &slots.values {
                    tracer.mark_value(val);
                }
            }
            GcNode::Array(id) => {
                if !self.heap.arrays.is_live(id.0)
                    || self.heap.arrays.color(id.0) != MarkColor::White
                {
                    return;
                }
                self.heap.arrays.set_color(id.0, MarkColor::Black);
                let arr = self.heap.arrays.get(id.0);
                for &val in &arr.elements {
                    tracer.mark_value(val);
                }
                if let Some(p) = arr.props {
                    tracer.mark_object(p);
                }
            }
            GcNode::Function(id) => {
                if !self.heap.functions.is_live(id.0)
                    || self.heap.functions.color(id.0) != MarkColor::White
                {
                    return;
                }
                self.heap.functions.set_color(id.0, MarkColor::Black);
                let func = self.heap.functions.get(id.0);
                for &uv in &func.upvalues {
                    tracer.mark_upvalue(uv);
                }
                if let Some(b) = func.backing_object {
                    tracer.mark_object(b);
                }
                if let Some(p) = func.prototype_prop {
                    tracer.mark_object(p);
                }
                if let Some(h) = func.home_object {
                    tracer.mark_object(h);
                }
                if let Some(owner) = func.lexical_super_owner {
                    tracer.mark_function(owner);
                }
                if let Some(cell) = func.lexical_super_init {
                    tracer.mark_upvalue(cell);
                }
                if let Some(cell) = func.lexical_this_placeholder {
                    tracer.mark_upvalue(cell);
                }
                match func.lexical_this {
                    Some(LexicalThis::Value(v)) => tracer.mark_value(v),
                    Some(LexicalThis::Cell(cell)) => tracer.mark_upvalue(cell),
                    None => {}
                }
                tracer.mark_value(func.lexical_new_target);
            }
            GcNode::Upvalue(id) => {
                if !self.heap.upvalues.is_live(id.0)
                    || self.heap.upvalues.color(id.0) != MarkColor::White
                {
                    return;
                }
                self.heap.upvalues.set_color(id.0, MarkColor::Black);
                let uv = *self.heap.upvalues.get(id.0);
                if let UpvalueState::Closed(val) = uv.state {
                    tracer.mark_value(val);
                }
            }
            GcNode::String(id) => {
                if !self.heap.strings.is_live(id.0)
                    || self.heap.strings.color(id.0) != MarkColor::White
                {
                    return;
                }
                self.heap.strings.set_color(id.0, MarkColor::Black);
            }
            GcNode::HostObject(id) => {
                if !self.heap.host_objects.is_live(id.0)
                    || self.heap.host_objects.color(id.0) != MarkColor::White
                {
                    return;
                }
                self.heap.host_objects.set_color(id.0, MarkColor::Black);
                let host = Rc::clone(self.heap.host_objects.get(id.0));
                if let Ok(guard) = host.try_borrow() {
                    guard.trace(tracer);
                };
            }
            GcNode::Accessor(id) => {
                if !self.heap.accessors.is_live(id.0)
                    || self.heap.accessors.color(id.0) != MarkColor::White
                {
                    return;
                }
                self.heap.accessors.set_color(id.0, MarkColor::Black);
                let pair = *self.heap.accessors.get(id.0);
                tracer.mark_value(pair.getter);
                tracer.mark_value(pair.setter);
            }
            GcNode::Exotic(id) => {
                if !self.heap.exotics.is_live(id.0)
                    || self.heap.exotics.color(id.0) != MarkColor::White
                {
                    return;
                }
                self.heap.exotics.set_color(id.0, MarkColor::Black);
                match self.heap.exotics.get(id.0) {
                    ExoticData::Error { .. } | ExoticData::Date(_) | ExoticData::RegExp(_) => {}
                    ExoticData::Promise(rec) => {
                        match rec.state {
                            PromiseState::Pending => {}
                            PromiseState::Fulfilled(v) | PromiseState::Rejected(v) => {
                                tracer.mark_value(v);
                            }
                        }
                        for r in &rec.reactions {
                            match r {
                                PromiseReaction::Callback {
                                    on_fulfill,
                                    on_reject,
                                    target,
                                    cap_resolve,
                                    cap_reject,
                                } => {
                                    tracer.mark_value(*on_fulfill);
                                    tracer.mark_value(*on_reject);
                                    tracer.mark_value(*cap_resolve);
                                    tracer.mark_value(*cap_reject);
                                    if let Some(t) = target {
                                        tracer.mark_object(*t);
                                    }
                                }
                                PromiseReaction::ResumeAsync { frame_id } => {
                                    tracer.mark_async_frame(*frame_id);
                                }
                            }
                        }
                    }
                    ExoticData::AsyncFromSyncIterator {
                        iterator,
                        next_method,
                    } => {
                        tracer.mark_value(*iterator);
                        tracer.mark_value(*next_method);
                    }
                    ExoticData::Generator(gen) => {
                        tracer.mark_value(gen.func_val);
                        tracer.mark_value(gen.this_val);
                        for &v in &gen.regs {
                            tracer.mark_value(v);
                        }
                        for &uv in &gen.upvalues {
                            tracer.mark_upvalue(uv);
                        }
                        for &(_, uv) in &gen.suspended_upvalues {
                            tracer.mark_upvalue(uv);
                        }
                        for &arg in &gen.raw_args {
                            tracer.mark_value(arg);
                        }
                        for req in &gen.requests {
                            tracer.mark_object(req.promise);
                            tracer.mark_value(req.arg);
                        }
                        if let Some(p) = gen.current_request {
                            tracer.mark_object(p);
                        }
                    }
                    ExoticData::Map(m) => {
                        for &(k, v) in &m.entries {
                            tracer.mark_value(k);
                            tracer.mark_value(v);
                        }
                    }
                    ExoticData::Set(s) => {
                        for &v in &s.values {
                            tracer.mark_value(v);
                        }
                    }
                    ExoticData::WeakMap(_) | ExoticData::WeakSet(_) | ExoticData::WeakRef(_) => {
                        // Weak keys/targets are handled by mark_ephemerons() and pruned in sweep_all().
                    }
                    ExoticData::FinalizationRegistry(reg) => {
                        tracer.mark_value(reg.cleanup_callback);
                        for registration in &reg.registrations {
                            tracer.mark_value(registration.held_value);
                        }
                    }
                    ExoticData::Proxy {
                        target, handler, ..
                    } => {
                        tracer.mark_value(*target);
                        tracer.mark_value(*handler);
                    }
                    ExoticData::ArrayBuffer(buf_id) | ExoticData::SharedArrayBuffer(buf_id) => {
                        tracer.mark_buffer(*buf_id);
                    }
                    ExoticData::TypedArray(ta) => {
                        tracer.mark_object(ta.buffer_obj);
                        tracer.mark_buffer(ta.buffer_id);
                    }
                    ExoticData::DataView {
                        buffer_obj,
                        buffer_id,
                        ..
                    } => {
                        tracer.mark_object(*buffer_obj);
                        tracer.mark_buffer(*buffer_id);
                    }
                    ExoticData::HtmlDda => {}
                }
            }
            GcNode::AsyncFrame(id) => {
                if !self.heap.async_frames.is_live(id.0)
                    || self.heap.async_frames.color(id.0) != MarkColor::White
                {
                    return;
                }
                self.heap.async_frames.set_color(id.0, MarkColor::Black);
                let snap = self.heap.async_frames.get(id.0);
                tracer.mark_value(snap.func_val);
                tracer.mark_value(snap.this_val);
                tracer.mark_value(snap.new_target);
                if let Some(cell) = snap.this_cell {
                    tracer.mark_upvalue(cell);
                }
                if let Some(cell) = snap.super_init_cell {
                    tracer.mark_upvalue(cell);
                }
                if let Some(cell) = snap.this_placeholder_cell {
                    tracer.mark_upvalue(cell);
                }
                if let Some(promise) = snap.promise {
                    tracer.mark_object(promise);
                }
                if let Some(ns) = snap.module_ns {
                    tracer.mark_object(ns);
                }
                if let Some(gen_id) = snap.generator_id {
                    tracer.mark_object(gen_id);
                }
                for &v in &snap.regs {
                    tracer.mark_value(v);
                }
                for &uv in &snap.upvalues {
                    tracer.mark_upvalue(uv);
                }
                for &(_, uv) in &snap.suspended_upvalues {
                    tracer.mark_upvalue(uv);
                }
                for &arg in &snap.raw_args {
                    tracer.mark_value(arg);
                }
            }
            GcNode::NativeFn(id) => {
                let Some(entry) = self.heap.native_fn(id) else {
                    return;
                };
                if entry.color != MarkColor::White {
                    return;
                }
                if let Some(entry) = self.heap.native_fn_mut(id) {
                    entry.color = MarkColor::Black;
                }
                let Some(entry) = self.heap.native_fn(id) else {
                    return;
                };
                if let Some(backing) = entry.backing_object {
                    tracer.mark_object(backing);
                }
                match &entry.kind {
                    NativeKind::Plain(_) => {}
                    NativeKind::PromiseSettler { promise, guard, .. } => {
                        tracer.mark_object(*promise);
                        tracer.mark_object(*guard);
                    }
                    NativeKind::PromiseAllStep {
                        results,
                        remaining,
                        resolve,
                        guard,
                        ..
                    }
                    | NativeKind::PromiseAllSettledStep {
                        results,
                        remaining,
                        resolve,
                        guard,
                        ..
                    } => {
                        tracer.mark_array(*results);
                        tracer.mark_object(*remaining);
                        tracer.mark_value(*resolve);
                        tracer.mark_object(*guard);
                    }
                    NativeKind::PromiseAnyRejectStep {
                        errors,
                        remaining,
                        reject,
                        guard,
                        ..
                    } => {
                        tracer.mark_array(*errors);
                        tracer.mark_object(*remaining);
                        tracer.mark_value(*reject);
                        tracer.mark_object(*guard);
                    }
                    NativeKind::PromiseFinallyClosure { callback, ctor, .. } => {
                        tracer.mark_value(*callback);
                        tracer.mark_value(*ctor);
                    }
                    NativeKind::PromiseFinallyValue { value, .. } => {
                        tracer.mark_value(*value);
                    }
                    NativeKind::Bound {
                        target,
                        bound_this,
                        bound_args,
                    } => {
                        tracer.mark_value(*target);
                        tracer.mark_value(*bound_this);
                        for &arg in bound_args {
                            tracer.mark_value(arg);
                        }
                    }
                    NativeKind::ModuleImportFulfill { promise } => {
                        tracer.mark_object(*promise);
                    }
                    NativeKind::ReturnCompletion { value } => {
                        tracer.mark_value(*value);
                    }
                    NativeKind::PromiseCapabilityExecutor { holder } => {
                        tracer.mark_object(*holder);
                    }
                    NativeKind::AsyncFromSyncOnFulfill { .. } => {}
                    NativeKind::AsyncFromSyncOnReject { iterator, .. } => {
                        tracer.mark_value(*iterator);
                    }
                    NativeKind::EvalBindingGet { uv, .. }
                    | NativeKind::EvalBindingSet { uv, .. } => {
                        tracer.mark_upvalue(*uv);
                    }
                }
            }
            GcNode::Symbol(id) => {
                if !self.heap.symbols.is_live(id.0)
                    || self.heap.symbols.color(id.0) != MarkColor::White
                {
                    return;
                }
                self.heap.symbols.set_color(id.0, MarkColor::Black);
            }
            GcNode::Buffer(id) => {
                if !self.heap.buffers.is_live(id.0)
                    || self.heap.buffers.color(id.0) != MarkColor::White
                {
                    return;
                }
                self.heap.buffers.set_color(id.0, MarkColor::Black);
            }
            GcNode::BigInt(id) => {
                if !self.heap.bigints.is_live(id.0)
                    || self.heap.bigints.color(id.0) != MarkColor::White
                {
                    return;
                }
                self.heap.bigints.set_color(id.0, MarkColor::Black);
            }
        }
    }

    fn is_node_white(&self, node: GcNode) -> bool {
        match node {
            GcNode::Object(id) => {
                self.heap.objects.is_live(id.0) && self.heap.objects.color(id.0) == MarkColor::White
            }
            GcNode::Array(id) => {
                self.heap.arrays.is_live(id.0) && self.heap.arrays.color(id.0) == MarkColor::White
            }
            GcNode::Function(id) => {
                self.heap.functions.is_live(id.0)
                    && self.heap.functions.color(id.0) == MarkColor::White
            }
            GcNode::NativeFn(id) => self
                .heap
                .native_fn(id)
                .is_some_and(|entry| entry.color == MarkColor::White),
            GcNode::Symbol(id) => {
                self.heap.symbols.is_live(id.0) && self.heap.symbols.color(id.0) == MarkColor::White
            }
            GcNode::Upvalue(id) => {
                self.heap.upvalues.is_live(id.0)
                    && self.heap.upvalues.color(id.0) == MarkColor::White
            }
            GcNode::String(id) => {
                self.heap.strings.is_live(id.0) && self.heap.strings.color(id.0) == MarkColor::White
            }
            GcNode::HostObject(id) => {
                self.heap.host_objects.is_live(id.0)
                    && self.heap.host_objects.color(id.0) == MarkColor::White
            }
            GcNode::Accessor(id) => {
                self.heap.accessors.is_live(id.0)
                    && self.heap.accessors.color(id.0) == MarkColor::White
            }
            GcNode::Exotic(id) => {
                self.heap.exotics.is_live(id.0) && self.heap.exotics.color(id.0) == MarkColor::White
            }
            GcNode::AsyncFrame(id) => {
                self.heap.async_frames.is_live(id.0)
                    && self.heap.async_frames.color(id.0) == MarkColor::White
            }
            GcNode::Buffer(id) => {
                self.heap.buffers.is_live(id.0) && self.heap.buffers.color(id.0) == MarkColor::White
            }
            GcNode::BigInt(id) => {
                self.heap.bigints.is_live(id.0) && self.heap.bigints.color(id.0) == MarkColor::White
            }
        }
    }

    fn mark_ephemerons(&mut self, tracer: &mut Tracer) {
        let live_exotics: Vec<u32> = self.heap.exotics.iter_live_ids().collect();
        loop {
            let mut marked_any = false;
            for &ex_id in &live_exotics {
                if self.heap.exotics.color(ex_id) != MarkColor::Black {
                    continue;
                }
                let pairs = match self.heap.exotics.get(ex_id) {
                    ExoticData::WeakMap(entries) => entries.clone(),
                    _ => continue,
                };
                for (k, v) in pairs {
                    if weak_key_is_black(&self.heap, k) {
                        tracer.mark_value(v);
                        while let Some(node) = tracer.gray_stack.pop() {
                            if self.is_node_white(node) {
                                marked_any = true;
                                self.trace_one_node(node, tracer);
                            }
                        }
                    }
                }
            }
            if !marked_any {
                break;
            }
        }
    }

    fn prune_weak_containers(&mut self) {
        // Prune dead weak keys before sweeping arenas so colors are still accurate.
        let live_exotics: Vec<u32> = self.heap.exotics.iter_live_ids().collect();
        for ex_id in live_exotics {
            if matches!(
                self.heap.exotics.get(ex_id),
                ExoticData::FinalizationRegistry(_)
            ) {
                if self.heap.exotics.color(ex_id) != MarkColor::Black {
                    continue;
                }
                let (realm, cleanup_callback, dead_values, keep_flags) = {
                    let ExoticData::FinalizationRegistry(reg) = self.heap.exotics.get(ex_id) else {
                        continue;
                    };
                    let mut dead_values = Vec::new();
                    let mut keep_flags = Vec::with_capacity(reg.registrations.len());
                    for registration in &reg.registrations {
                        let alive = weak_key_is_black(&self.heap, registration.target);
                        keep_flags.push(alive);
                        if !alive {
                            dead_values.push(registration.held_value);
                        }
                    }
                    (reg.realm, reg.cleanup_callback, dead_values, keep_flags)
                };
                if !dead_values.is_empty() {
                    if let ExoticData::FinalizationRegistry(reg) = self.heap.exotics.get_mut(ex_id)
                    {
                        let mut idx = 0usize;
                        reg.registrations.retain(|_| {
                            let keep = keep_flags.get(idx).copied().unwrap_or(false);
                            idx += 1;
                            keep
                        });
                    }
                    if self.is_realm_alive(realm) {
                        for held_value in dead_values {
                            self.heap.write_barrier(cleanup_callback);
                            self.heap.write_barrier(held_value);
                            self.microtasks.enqueue_job(
                                realm,
                                MicrotaskJob::FinalizationRegistryCleanup {
                                    callback: cleanup_callback,
                                    held_value,
                                },
                            );
                        }
                    }
                }
                continue;
            }
            let is_weak = matches!(
                self.heap.exotics.get(ex_id),
                ExoticData::WeakMap(_) | ExoticData::WeakSet(_) | ExoticData::WeakRef(_)
            );
            if !is_weak {
                continue;
            }
            if let ExoticData::WeakRef(Some(target)) = self.heap.exotics.get(ex_id) {
                if !weak_key_is_black(&self.heap, *target) {
                    *self.heap.exotics.get_mut(ex_id) = ExoticData::WeakRef(None);
                }
                continue;
            }
            let alive_map: Option<Vec<(WeakKey, JsValue)>> = match self.heap.exotics.get(ex_id) {
                ExoticData::WeakMap(entries) => Some(
                    entries
                        .iter()
                        .copied()
                        .filter(|&(k, _)| weak_key_is_black(&self.heap, k))
                        .collect(),
                ),
                _ => None,
            };
            if let Some(filtered) = alive_map {
                *self.heap.exotics.get_mut(ex_id) = ExoticData::WeakMap(filtered);
                continue;
            }
            let alive_set: Option<Vec<WeakKey>> = match self.heap.exotics.get(ex_id) {
                ExoticData::WeakSet(keys) => Some(
                    keys.iter()
                        .copied()
                        .filter(|&k| weak_key_is_black(&self.heap, k))
                        .collect(),
                ),
                _ => None,
            };
            if let Some(filtered) = alive_set {
                *self.heap.exotics.get_mut(ex_id) = ExoticData::WeakSet(filtered);
            }
        }
    }

    pub fn to_primitive(
        &mut self,
        realm: RealmId,
        val: JsValue,
        hint: &str,
    ) -> Result<JsValue, VmError> {
        if !Self::is_object_like(val) {
            return Ok(val);
        }
        let root = self.push_root(val);
        let to_prim_key = PropKey::Symbol(SymbolId::TO_PRIMITIVE);
        let method = self.get_value_prop_with_getter_key(realm, val, to_prim_key)?;
        if method.is_nullish() {
            if let Some(obj_id) = val.as_object() {
                if let Some(s) = self.string_wrapper_value(obj_id) {
                    self.pop_roots(root);
                    return Ok(s);
                }
            }
        }
        if !method.is_nullish() {
            if !method.is_function() {
                self.pop_roots(root);
                return Err(VmError::TypeError("@@toPrimitive is not a function".into()));
            }
            let hint_val = self.alloc_string_value(hint);
            let res = self.call_value(realm, method, val, &[hint_val])?;
            self.pop_roots(root);
            if Self::is_object_like(res) {
                return Err(VmError::TypeError(
                    "Cannot convert object to primitive value".into(),
                ));
            }
            return Ok(res);
        }
        let is_date = val.as_object().is_some_and(|obj_id| {
            let ex = self.heap.objects.get(obj_id.0).exotic;
            ex != ObjectRecord::NO_EXOTIC
                && matches!(self.heap.exotics.get(ex), ExoticData::Date(_))
        });
        let order = if hint == "string" || (hint == "default" && is_date) {
            [AtomId::TO_STRING, AtomId::VALUE_OF]
        } else {
            [AtomId::VALUE_OF, AtomId::TO_STRING]
        };
        for m_atom in order {
            let m = self.get_value_prop_with_getter_key(realm, val, m_atom.into())?;
            if m.is_function() {
                let res = self.call_value(realm, m, val, &[])?;
                if !Self::is_object_like(res) {
                    self.pop_roots(root);
                    return Ok(res);
                }
            }
        }
        self.pop_roots(root);
        Err(VmError::TypeError(
            "Cannot convert object to primitive value".into(),
        ))
    }

    pub fn get_object_prop_with_getter(
        &mut self,
        realm: RealmId,
        obj_id: ObjectId,
        key: PropKey,
    ) -> Result<JsValue, VmError> {
        self.get_object_prop_with_receiver(realm, obj_id, JsValue::from_object(obj_id), key)
    }

    pub fn get_object_prop_with_receiver(
        &mut self,
        realm: RealmId,
        obj_id: ObjectId,
        receiver: JsValue,
        key: PropKey,
    ) -> Result<JsValue, VmError> {
        if let PropKey::Atom(atom) = key {
            if self.is_wrapper_internal_atom(atom) {
                return Ok(JsValue::UNDEFINED);
            }
        }
        if crate::builtins::proxy_reflect::get_proxy(self, obj_id).is_some() {
            return crate::builtins::proxy_reflect::proxy_get(self, realm, obj_id, key, receiver);
        }
        if let Some(s) = self.string_wrapper_value(obj_id) {
            if let Some(v) = self.string_own_value(s, key) {
                return Ok(v);
            }
        }
        let Some((val, flags)) = self.heap.lookup_property_entry(obj_id, key) else {
            return Ok(JsValue::UNDEFINED);
        };
        if flags.is_accessor() {
            let getter = val
                .as_accessor()
                .map(|id| self.heap.accessors.get(id.0).getter)
                .unwrap_or(JsValue::UNDEFINED);
            if getter.is_function() {
                return self.call_value(realm, getter, receiver, &[]);
            }
            return Ok(JsValue::UNDEFINED);
        }
        if val.is_tdz() {
            return Err(VmError::ReferenceError(
                "cannot access lexical variable before initialization".into(),
            ));
        }
        Ok(val)
    }

    pub fn set_object_prop_with_setter(
        &mut self,
        realm: RealmId,
        obj_id: ObjectId,
        key: PropKey,
        value: JsValue,
    ) -> Result<(), VmError> {
        self.set_object_prop_with_setter_checked(realm, obj_id, key, value, false)
    }

    fn set_object_prop_with_setter_checked(
        &mut self,
        realm: RealmId,
        obj_id: ObjectId,
        key: PropKey,
        value: JsValue,
        strict: bool,
    ) -> Result<(), VmError> {
        self.set_object_prop_with_receiver_checked(
            realm,
            obj_id,
            JsValue::from_object(obj_id),
            key,
            value,
            strict,
        )
    }

    fn set_object_prop_with_receiver_checked(
        &mut self,
        realm: RealmId,
        obj_id: ObjectId,
        receiver: JsValue,
        key: PropKey,
        value: JsValue,
        strict: bool,
    ) -> Result<(), VmError> {
        if crate::builtins::proxy_reflect::get_proxy(self, obj_id).is_some() {
            let ok = crate::builtins::proxy_reflect::proxy_set(
                self, realm, obj_id, key, value, receiver,
            )?;
            if ok || !strict {
                return Ok(());
            }
            return Err(VmError::TypeError(
                "Proxy set trap returned a falsy value".into(),
            ));
        }
        let _ = self.ordinary_set_property(realm, obj_id, receiver, key, value, strict)?;
        Ok(())
    }

    pub(crate) fn is_module_namespace(&self, realm: RealmId, obj_id: ObjectId) -> bool {
        self.realms.get(realm.0 as usize).is_some_and(|realm_data| {
            !realm_data.destroyed && realm_data.module_records.contains_key(&obj_id)
        })
    }

    fn ordinary_set_property(
        &mut self,
        realm: RealmId,
        obj_id: ObjectId,
        receiver: JsValue,
        key: PropKey,
        value: JsValue,
        strict: bool,
    ) -> Result<bool, VmError> {
        if self.is_module_namespace(realm, obj_id) {
            if strict {
                return Err(VmError::TypeError(
                    "Cannot assign to read only property of module namespace".into(),
                ));
            }
            return Ok(false);
        }
        if let Some(s) = self.string_wrapper_value(obj_id) {
            if self.string_own_key_exists(s, key) {
                if strict {
                    return Err(VmError::TypeError(
                        "Cannot assign to read only property".into(),
                    ));
                }
                return Ok(false);
            }
        }
        if let Some(rec) = crate::builtins::typed_array::get_typed_array(self, obj_id) {
            if let PropKey::Atom(atom) = key {
                if let Some(index) = Self::canonical_numeric_index_string(self.atoms.get(atom)) {
                    if index.is_finite()
                        && index.fract() == 0.0
                        && !(index == 0.0 && index.is_sign_negative())
                        && index >= 0.0
                    {
                        crate::builtins::typed_array::write_ta_elem(
                            self,
                            rec,
                            index as usize,
                            value,
                        );
                    }
                    return Ok(true);
                }
            }
        }
        if let Some((existing, flags)) = self.heap.lookup_own_property_entry(obj_id, key) {
            if flags.is_accessor() {
                let setter = existing
                    .as_accessor()
                    .map(|id| self.heap.accessors.get(id.0).setter)
                    .unwrap_or(JsValue::UNDEFINED);
                if setter.is_function() {
                    let _ = self.call_value(realm, setter, receiver, &[value])?;
                    return Ok(false);
                }
                if strict {
                    return Err(VmError::TypeError(
                        "Cannot set property which has only a getter".into(),
                    ));
                }
                return Ok(false);
            }
            if !flags.is_writable() {
                if strict {
                    return Err(VmError::TypeError(
                        "Cannot assign to read only property".into(),
                    ));
                }
                return Ok(false);
            }
            let _ = self.heap.set_own_property_key(obj_id, key, value);
            return Ok(true);
        }
        let proto_opt = {
            let shape = self.heap.objects.get(obj_id.0).shape;
            self.heap.shapes.get(shape).prototype
        };
        if let Some(proto_id) = proto_opt {
            if let Some((existing, flags)) = self.heap.lookup_property_entry(proto_id, key) {
                if flags.is_accessor() {
                    let setter = existing
                        .as_accessor()
                        .map(|id| self.heap.accessors.get(id.0).setter)
                        .unwrap_or(JsValue::UNDEFINED);
                    if setter.is_function() {
                        let _ = self.call_value(realm, setter, receiver, &[value])?;
                        return Ok(false);
                    }
                    if strict {
                        return Err(VmError::TypeError(
                            "Cannot set property which has only a getter".into(),
                        ));
                    }
                    return Ok(false);
                }
                if !flags.is_writable() {
                    if strict {
                        return Err(VmError::TypeError(
                            "Cannot assign to read only property".into(),
                        ));
                    }
                    return Ok(false);
                }
            } else {
                let mut cursor = Some(proto_id);
                while let Some(candidate) = cursor {
                    if let Some(rec) =
                        crate::builtins::typed_array::get_typed_array(self, candidate)
                    {
                        if let PropKey::Atom(atom) = key {
                            if let Some(index) =
                                Self::canonical_numeric_index_string(self.atoms.get(atom))
                            {
                                let valid = index.is_finite()
                                    && index.fract() == 0.0
                                    && !(index == 0.0 && index.is_sign_negative())
                                    && index >= 0.0
                                    && (index as usize) < rec.length;
                                if !valid {
                                    return Ok(true);
                                }
                                if !self.heap.is_extensible(obj_id) {
                                    if strict {
                                        return Err(VmError::TypeError(
                                            "Cannot add property to a non-extensible object".into(),
                                        ));
                                    }
                                    return Ok(false);
                                }
                                if !self.heap.set_own_property_key(obj_id, key, value) {
                                    if strict {
                                        return Err(VmError::TypeError(
                                            "Cannot assign to property".into(),
                                        ));
                                    }
                                    return Ok(false);
                                }
                                return Ok(true);
                            }
                        }
                        break;
                    }
                    let shape = self.heap.objects.get(candidate.0).shape;
                    cursor = self.heap.shapes.get(shape).prototype;
                }
            }
        }
        if !self.heap.is_extensible(obj_id) {
            if strict {
                return Err(VmError::TypeError(
                    "Cannot add property to a non-extensible object".into(),
                ));
            }
            return Ok(false);
        }
        if !self.heap.set_own_property_key(obj_id, key, value) {
            if strict {
                return Err(VmError::TypeError("Cannot assign to property".into()));
            }
            return Ok(false);
        }
        Ok(true)
    }

    fn capture_upvalue(&mut self, abs_reg: usize) -> UpvalueId {
        for &(slot, uv_id) in &self.open_upvalues {
            if slot == abs_reg {
                return uv_id;
            }
        }
        let uv_id = self.heap.alloc_upvalue(UpvalueState::Open(abs_reg));
        self.open_upvalues.push((abs_reg, uv_id));
        uv_id
    }

    fn close_upvalues_from(&mut self, min_abs_reg: usize) {
        let mut i = 0;
        while i < self.open_upvalues.len() {
            let (slot, uv_id) = self.open_upvalues[i];
            if slot >= min_abs_reg {
                let val = self.regs[slot];
                self.heap.write_barrier(val);
                self.heap.upvalues.get_mut(uv_id.0).state = UpvalueState::Closed(val);
                self.open_upvalues.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    fn suspend_upvalues_from(&mut self, min_abs_reg: usize) -> Vec<(usize, UpvalueId)> {
        let mut suspended = Vec::new();
        let mut i = 0;
        while i < self.open_upvalues.len() {
            let (slot, uv_id) = self.open_upvalues[i];
            if slot >= min_abs_reg {
                let val = self.regs[slot];
                self.heap.write_barrier(val);
                self.heap.upvalues.get_mut(uv_id.0).state = UpvalueState::Closed(val);
                suspended.push((slot - min_abs_reg, uv_id));
                self.open_upvalues.swap_remove(i);
            } else {
                i += 1;
            }
        }
        suspended
    }

    fn restore_upvalues(&mut self, reg_base: usize, suspended: &[(usize, UpvalueId)]) {
        for &(offset, uv_id) in suspended {
            let abs = reg_base + offset;
            if abs >= self.regs.len() {
                continue;
            }
            if let UpvalueState::Closed(val) = self.heap.upvalues.get(uv_id.0).state {
                self.regs[abs] = val;
                self.heap.write_barrier(val);
            }
            self.heap.upvalues.get_mut(uv_id.0).state = UpvalueState::Open(abs);
            if !self.open_upvalues.iter().any(|&(slot, _)| slot == abs) {
                self.open_upvalues.push((abs, uv_id));
            }
        }
    }

    #[inline]
    fn tick_fuel(&mut self) -> Result<(), VmError> {
        if self.max_fuel > 0 {
            if self.fuel == 0 {
                return Err(VmError::Interrupted);
            }
            self.fuel -= 1;
        }
        if self.interrupt.is_interrupted() {
            return Err(VmError::Interrupted);
        }
        self.interrupt_poll_counter = self.interrupt_poll_counter.wrapping_add(1);
        if (self.interrupt_poll_counter & 1023) == 0 && self.hooks.check_interrupt() {
            return Err(VmError::Interrupted);
        }
        Ok(())
    }

    /// Single work checkpoint for long native/builtin loops and walks.
    /// Consumes one fuel unit (unless fuel is disabled) and checks both the
    /// atomic interrupt flag and the host interrupt hook.
    #[inline]
    pub(crate) fn tick_work(&mut self) -> Result<(), VmError> {
        if self.max_fuel > 0 {
            if self.fuel == 0 {
                return Err(VmError::Interrupted);
            }
            self.fuel -= 1;
        }
        if self.interrupt.is_interrupted() {
            return Err(VmError::Interrupted);
        }
        if self.hooks.check_interrupt() {
            return Err(VmError::Interrupted);
        }
        Ok(())
    }

    /// Throttled work check: ticks once every `WORK_TICK_INTERVAL` iterations.
    #[inline]
    pub(crate) fn work_step(&mut self, counter: &mut usize) -> Result<(), VmError> {
        *counter = counter.wrapping_add(1);
        if (*counter & (WORK_TICK_INTERVAL - 1)) == 0 {
            self.tick_work()?;
        }
        Ok(())
    }

    /// Throttled work check for allocation loops: also runs a GC safepoint.
    #[inline]
    pub(crate) fn alloc_work_step(&mut self, counter: &mut usize) -> Result<(), VmError> {
        *counter = counter.wrapping_add(1);
        if (*counter & (WORK_TICK_INTERVAL - 1)) == 0 {
            self.tick_work()?;
            self.gc_safepoint()?;
        }
        Ok(())
    }

    /// Checks the configured byte budget for an upcoming allocation of
    /// `extra` bytes, collecting garbage once before failing.
    pub(crate) fn ensure_heap_bytes(&mut self, extra: usize) -> Result<(), VmError> {
        let Some(limit) = self.heap.max_heap_bytes else {
            return Ok(());
        };
        if self.approx_heap_bytes().saturating_add(extra) < limit {
            return Ok(());
        }
        self.collect_garbage();
        if self.approx_heap_bytes().saturating_add(extra) >= limit {
            return Err(VmError::OutOfMemory);
        }
        Ok(())
    }

    fn vm_error_to_thrown(&mut self, realm: RealmId, err: VmError) -> Result<JsValue, VmError> {
        match err {
            VmError::Throw(v) => Ok(v),
            VmError::TypeError(m) => Ok(make_error(self, realm, AtomId::TYPE_ERROR, &m)),
            VmError::ReferenceError(m) => Ok(make_error(self, realm, AtomId::REFERENCE_ERROR, &m)),
            VmError::SyntaxError(m) => Ok(make_error(self, realm, AtomId::SYNTAX_ERROR, &m)),
            VmError::RangeError(m) => Ok(make_error(self, realm, AtomId::RANGE_ERROR, &m)),
            VmError::UriError(m) => Ok(make_error(self, realm, AtomId::URI_ERROR, &m)),
            VmError::EvalError(m) => Ok(make_error(self, realm, AtomId::EVAL_ERROR, &m)),
            VmError::RuntimeError(m) => Ok(make_error(self, realm, AtomId::ERROR, &m)),
            uncatchable @ (VmError::Interrupted | VmError::OutOfMemory) => Err(uncatchable),
        }
    }

    fn handle_exception(
        &mut self,
        base_depth: usize,
        realm: RealmId,
        err: VmError,
    ) -> Result<(), VmError> {
        let return_completion = if let VmError::Throw(v) = err {
            self.return_completion_value(v)
        } else {
            None
        };
        let thrown = self.vm_error_to_thrown(realm, err)?;
        while self.frames.len() > base_depth {
            let frame_idx = self.frames.len() - 1;
            let proto_id = self.frames[frame_idx].proto_id;
            let cur_pc = self.frames[frame_idx].pc.saturating_sub(1) as u32;
            let matched = self.heap.protos[proto_id as usize]
                .exception_handlers
                .iter()
                .filter(|eh| {
                    cur_pc >= eh.try_start
                        && cur_pc < eh.try_end
                        && (return_completion.is_none() || eh.is_finally || eh.runs_on_return)
                })
                .min_by_key(|eh| {
                    (
                        eh.try_end.saturating_sub(eh.try_start),
                        u8::from(eh.is_finally),
                    )
                })
                .copied();
            if let Some(eh) = matched {
                let reg_base = self.frames[frame_idx].reg_base;
                self.close_upvalues_from(reg_base + eh.scope_close_reg as usize);
                self.regs[reg_base + eh.exception_reg as usize] = thrown;
                self.frames[frame_idx].pc = eh.handler_pc as usize;
                return Ok(());
            }
            let popped = self.frames.pop().unwrap();
            self.close_upvalues_from(popped.reg_base);
            self.regs.truncate(popped.reg_base);
            if let Some(gen_id) = popped.active_generator {
                if self.generator_is_async(gen_id) {
                    if let Some(value) = return_completion {
                        self.complete_async_generator_with_value(gen_id, value)?;
                    } else {
                        self.complete_async_generator_with_reject(gen_id, thrown);
                    }
                    if popped.is_top || self.frames.len() <= base_depth {
                        return Ok(());
                    }
                    continue;
                }
                if let Some(value) = return_completion {
                    set_generator_completed(self, gen_id);
                    self.pending_generator_return = Some(value);
                    if popped.is_top || self.frames.len() <= base_depth {
                        return Ok(());
                    }
                    continue;
                }
                set_generator_completed(self, gen_id);
            }
            if let Some(p) = popped.async_promise {
                reject_promise(self, p, thrown);
                if popped.module_entry_initial {
                    return Err(VmError::Throw(thrown));
                }
                if popped.is_top || self.frames.len() <= base_depth {
                    return Ok(());
                }
                self.regs[popped.ret_reg] = JsValue::from_object(p);
                return Ok(());
            }
            if popped.is_top {
                break;
            }
        }
        Err(VmError::Throw(thrown))
    }

    #[allow(clippy::too_many_arguments)]
    fn invoke_dispatch(
        &mut self,
        realm: RealmId,
        ret_abs_reg: usize,
        callee: JsValue,
        this_val: JsValue,
        args: Vec<JsValue>,
        is_construct: bool,
        new_target: JsValue,
    ) -> Result<Option<JsValue>, VmError> {
        if let Some(host_id) = callee.as_host_object() {
            let value = if is_construct {
                if !self.host_is_constructor(host_id) {
                    return Err(VmError::TypeError("value is not a constructor".into()));
                }
                self.host_construct_object(realm, host_id, &args, new_target)?
            } else {
                if !self.host_is_callable(host_id) {
                    return Err(VmError::TypeError("value is not callable".into()));
                }
                self.host_call_object(realm, host_id, this_val, &args)?
            };
            return Ok(Some(value));
        }
        if let Some(nf_id) = callee.as_native_fn() {
            let Some(entry) = self.heap.native_fn(nf_id) else {
                return Err(VmError::TypeError("value is not a function".into()));
            };
            if is_construct && !entry.is_constructor {
                return Err(VmError::TypeError("value is not a constructor".into()));
            }
            if is_construct {
                if let NativeKind::Bound {
                    target, bound_args, ..
                } = entry.kind.clone()
                {
                    let mut combined = Vec::with_capacity(bound_args.len() + args.len());
                    combined.extend_from_slice(&bound_args);
                    combined.extend_from_slice(&args);
                    let effective_new_target = if new_target == callee {
                        target
                    } else {
                        new_target
                    };
                    return self.invoke_dispatch(
                        realm,
                        ret_abs_reg,
                        target,
                        JsValue::UNDEFINED,
                        combined,
                        true,
                        effective_new_target,
                    );
                }
            }
            let v = self.call_native(nf_id, realm, this_val, &args, is_construct, new_target)?;
            return Ok(Some(v));
        }
        if let Some(obj_id) = callee.as_object() {
            if crate::builtins::proxy_reflect::get_proxy(self, obj_id).is_some() {
                let v = if is_construct {
                    crate::builtins::proxy_reflect::proxy_construct_with_new_target(
                        self, realm, obj_id, &args, new_target,
                    )?
                } else {
                    crate::builtins::proxy_reflect::proxy_apply(
                        self, realm, obj_id, this_val, &args,
                    )?
                };
                return Ok(Some(v));
            }
        }
        let Some(fn_id) = callee.as_function() else {
            return Err(VmError::TypeError(if is_construct {
                "value is not a constructor".into()
            } else {
                "value is not a function".into()
            }));
        };
        if is_construct && !self.heap.functions.get(fn_id.0).is_constructor {
            return Err(VmError::TypeError("value is not a constructor".into()));
        }
        let (
            new_proto_id,
            new_upvalues,
            new_realm,
            lexical_new_target,
            lexical_super_init,
            lexical_this_placeholder,
        ) = {
            let f = self.heap.functions.get(fn_id.0);
            (
                f.proto_id,
                f.upvalues.clone(),
                f.realm,
                f.lexical_new_target,
                f.lexical_super_init,
                f.lexical_this_placeholder,
            )
        };
        if !self.is_realm_alive(new_realm) {
            return Err(VmError::RuntimeError("realm has been destroyed".into()));
        }
        let (new_max_regs, param_count, is_async, is_generator, is_arrow, is_strict) = {
            let p = &self.heap.protos[new_proto_id as usize];
            (
                p.max_regs as usize,
                p.param_count as usize,
                p.is_async,
                p.is_generator,
                p.is_arrow,
                p.is_strict,
            )
        };
        let is_derived_constructor = self.heap.protos[new_proto_id as usize].is_derived_constructor;
        let (frame_this, this_cell, new_target, super_init_cell, this_placeholder_cell) =
            if is_construct {
                let default_proto = self.realms[realm.0 as usize].object_proto;
                let proto_obj =
                    self.prototype_from_constructor(realm, new_target, default_proto)?;
                let actual_this = JsValue::from_object(self.heap.alloc_object(Some(proto_obj)));
                if is_derived_constructor {
                    (
                        JsValue::TDZ,
                        Some(self.alloc_this_cell(JsValue::TDZ)),
                        new_target,
                        Some(self.alloc_super_init_cell()),
                        Some(self.alloc_this_cell(actual_this)),
                    )
                } else {
                    (actual_this, None, new_target, None, None)
                }
            } else if is_arrow {
                let (this_value, cell) = self.resolve_arrow_this(fn_id);
                (
                    this_value,
                    cell,
                    lexical_new_target,
                    lexical_super_init,
                    lexical_this_placeholder,
                )
            } else {
                let actual_this = self.coerce_call_this(new_realm, this_val, is_strict);
                if is_derived_constructor {
                    let placeholder = if Self::is_object_like(actual_this) {
                        actual_this
                    } else {
                        let proto_obj = self.ensure_function_prototype(new_realm, fn_id);
                        JsValue::from_object(self.heap.alloc_object(Some(proto_obj)))
                    };
                    (
                        JsValue::TDZ,
                        Some(self.alloc_this_cell(JsValue::TDZ)),
                        JsValue::UNDEFINED,
                        Some(self.alloc_super_init_cell()),
                        Some(self.alloc_this_cell(placeholder)),
                    )
                } else {
                    (actual_this, None, JsValue::UNDEFINED, None, None)
                }
            };
        if is_generator {
            let _ = (new_max_regs, param_count, is_async);
            let gen_obj = self.start_generator_call(
                new_proto_id,
                callee,
                new_realm,
                frame_this,
                new_upvalues,
                &args,
            )?;
            return Ok(Some(gen_obj));
        }
        let async_promise = if is_async {
            Some(alloc_promise(self, new_realm))
        } else {
            None
        };
        if self.frames.len() >= self.max_call_stack_depth {
            return Err(VmError::RangeError(
                "Maximum call stack size exceeded".into(),
            ));
        }

        let new_base = self.regs.len();
        self.regs
            .resize(new_base + new_max_regs, JsValue::UNDEFINED);
        let copy_count = param_count.min(args.len()).min(new_max_regs);
        self.regs[new_base..new_base + copy_count].copy_from_slice(&args[..copy_count]);
        self.frames.push(CallFrame {
            proto_id: new_proto_id,
            func_val: callee,
            realm: new_realm,
            pc: 0,
            reg_base: new_base,
            max_regs: new_max_regs,
            ret_reg: ret_abs_reg,
            this_val: frame_this,
            new_target,
            upvalues: new_upvalues,
            raw_args: args,
            async_promise,
            active_generator: None,
            is_top: false,
            is_construct,
            is_super_construct: false,
            module_ns: None,
            module_entry_initial: false,
            this_cell,
            super_init_cell,
            super_bind_throws: false,
            this_placeholder_cell,
        });
        Ok(None)
    }

    fn suspend_awaiting_promise(
        &mut self,
        frame_idx: usize,
        resume_reg: u8,
        target_p: ObjectId,
        generator_id: Option<ObjectId>,
        kind: SuspendedAsyncKind,
    ) -> Result<(bool, usize, Option<ObjectId>), VmError> {
        let async_p = self.frames[frame_idx].async_promise;
        if generator_id.is_none() && async_p.is_none() {
            return Err(VmError::SyntaxError("await outside async function".into()));
        }
        let reg_base = self.frames[frame_idx].reg_base;
        let suspended_upvalues = self.suspend_upvalues_from(reg_base);
        let this_val = self.frame_this_value(frame_idx);
        let popped = self.frames.pop().unwrap();
        let saved_regs = self.regs[popped.reg_base..popped.reg_base + popped.max_regs].to_vec();
        self.regs.truncate(popped.reg_base);
        let frame_id = self.heap.alloc_async_frame(SuspendedAsyncFrame {
            proto_id: popped.proto_id,
            func_val: popped.func_val,
            realm: popped.realm,
            pc: popped.pc,
            resume_reg: resume_reg as usize,
            resume_mode_reg: None,
            regs: saved_regs,
            this_val,
            new_target: popped.new_target,
            this_cell: popped.this_cell,
            super_init_cell: popped.super_init_cell,
            this_placeholder_cell: popped.this_placeholder_cell,
            upvalues: popped.upvalues,
            raw_args: popped.raw_args,
            promise: async_p,
            module_ns: popped.module_ns,
            generator_id,
            kind,
            suspended_upvalues,
        });
        attach_reaction(self, target_p, PromiseReaction::ResumeAsync { frame_id });
        Ok((popped.is_top, popped.ret_reg, async_p))
    }

    fn run_loop(&mut self, base_depth: usize) -> Result<JsValue, VmError> {
        macro_rules! try_vm {
            ($realm:expr, $expr:expr) => {
                match $expr {
                    Ok(v) => v,
                    Err(e) => {
                        self.handle_exception(base_depth, $realm, e)?;
                        if self.frames.len() <= base_depth {
                            return Ok(JsValue::UNDEFINED);
                        }
                        continue;
                    }
                }
            };
        }

        loop {
            let frame_idx = self.frames.len() - 1;
            let proto_id = self.frames[frame_idx].proto_id;
            let pc = self.frames[frame_idx].pc;
            let reg_base = self.frames[frame_idx].reg_base;
            let realm = self.frames[frame_idx].realm;

            let inst = self.heap.protos[proto_id as usize].code[pc];
            self.frames[frame_idx].pc = pc + 1;
            let op = inst.op();
            let a = inst.a() as usize;

            match op {
                OpCode::LoadUndefined => self.regs[reg_base + a] = JsValue::UNDEFINED,
                OpCode::LoadNull => self.regs[reg_base + a] = JsValue::NULL,
                OpCode::LoadBool => {
                    self.regs[reg_base + a] = JsValue::from_bool(inst.bx() != 0);
                }
                OpCode::LoadTdz => self.regs[reg_base + a] = JsValue::TDZ,
                OpCode::LoadSmi => {
                    self.regs[reg_base + a] = JsValue::from_int32(inst.sbx() as i32);
                }
                OpCode::SetFunctionName => {
                    let fn_val = self.regs[reg_base + a];
                    if let Constant::Atom(name) =
                        self.heap.protos[proto_id as usize].constants[inst.bx() as usize]
                    {
                        if let Some(fn_id) = fn_val.as_function() {
                            self.heap.functions.get_mut(fn_id.0).name_override = Some(name);
                        }
                    }
                }
                OpCode::LoadConst => {
                    let c = self.heap.protos[proto_id as usize].constants[inst.bx() as usize];
                    self.regs[reg_base + a] = match c {
                        Constant::Int(i) => JsValue::from_int32(i),
                        Constant::Float(f) => JsValue::from_f64(f),
                        Constant::Atom(atom) => {
                            if let Some(units) = self.atoms.utf16_units(atom) {
                                let units = units.to_vec();
                                crate::string::alloc_js_string_utf16(self, &units)
                            } else {
                                let s = self.atoms.get(atom);
                                if let Some(inline) = JsValue::try_from_inline_ascii(s) {
                                    inline
                                } else {
                                    JsValue::from_atom_str(atom)
                                }
                            }
                        }
                        Constant::BigInt(atom) => {
                            let raw = self.atoms.get(atom).to_string();
                            let bi = JsBigInt::parse_str(&raw).unwrap_or_default();
                            self.alloc_bigint_value(bi)
                        }
                    };
                }
                OpCode::Move => {
                    let b = inst.b() as usize;
                    self.regs[reg_base + a] = self.regs[reg_base + b];
                }
                OpCode::LoadThis => {
                    let val = self.frame_this_value(frame_idx);
                    if val.is_tdz() {
                        try_vm!(
                            realm,
                            Err(VmError::ReferenceError(
                                "Must call super constructor in derived class before accessing 'this' or returning from derived constructor"
                                    .into()
                            ))
                        );
                    }
                    self.regs[reg_base + a] = val;
                }
                OpCode::LoadCallee => {
                    self.regs[reg_base + a] = self.frames[frame_idx].func_val;
                }
                OpCode::ToObject => {
                    try_vm!(realm, self.gc_safepoint());
                    let val = self.regs[reg_base + a];
                    let obj = try_vm!(realm, self.object_value_from(realm, val));
                    self.regs[reg_base + a] = obj;
                }
                OpCode::LoadNewTarget => {
                    self.regs[reg_base + a] = self.frames[frame_idx].new_target;
                }
                OpCode::LoadImportMeta => {
                    self.regs[reg_base + a] = self
                        .module_stack
                        .last()
                        .map(|&(_, _, meta)| JsValue::from_object(meta))
                        .unwrap_or(JsValue::UNDEFINED);
                }
                OpCode::GetLocalWide => {
                    let slot = inst.bx() as usize;
                    self.regs[reg_base + a] = self.regs[reg_base + slot];
                }
                OpCode::SetLocalWide => {
                    let slot = inst.bx() as usize;
                    self.regs[reg_base + slot] = self.regs[reg_base + a];
                }
                OpCode::LoadTdzWide => {
                    let slot = inst.bx() as usize;
                    self.regs[reg_base + slot] = JsValue::TDZ;
                }
                OpCode::CheckTdzWide => {
                    let slot = inst.bx() as usize;
                    if self.regs[reg_base + slot].is_tdz() {
                        try_vm!(
                            realm,
                            Err(VmError::ReferenceError(
                                "cannot access lexical variable before initialization".into(),
                            ))
                        );
                    }
                }
                OpCode::CheckTdz => {
                    if self.regs[reg_base + a].is_tdz() {
                        try_vm!(
                            realm,
                            Err(VmError::ReferenceError(
                                "cannot access lexical variable before initialization".into(),
                            ))
                        );
                    }
                }
                OpCode::GetUpval => {
                    let uv_idx = inst.bx() as usize;
                    let uv_id = self.frames[frame_idx].upvalues[uv_idx];
                    let val = match self.heap.upvalues.get(uv_id.0).state {
                        UpvalueState::Open(slot) => self.regs[slot],
                        UpvalueState::Closed(v) => v,
                    };
                    if val.is_tdz() {
                        try_vm!(
                            realm,
                            Err(VmError::ReferenceError(
                                "cannot access lexical variable before initialization".into(),
                            ))
                        );
                    }
                    self.regs[reg_base + a] = val;
                }
                OpCode::SetUpval => {
                    let uv_idx = inst.bx() as usize;
                    let val = self.regs[reg_base + a];
                    let uv_id = self.frames[frame_idx].upvalues[uv_idx];
                    match self.heap.upvalues.get(uv_id.0).state {
                        UpvalueState::Open(slot) => {
                            if self.regs[slot].is_tdz() {
                                try_vm!(
                                    realm,
                                    Err(VmError::ReferenceError(
                                        "cannot assign lexical variable before initialization"
                                            .into(),
                                    ))
                                );
                            }
                            self.regs[slot] = val;
                        }
                        UpvalueState::Closed(prev) => {
                            if prev.is_tdz() {
                                try_vm!(
                                    realm,
                                    Err(VmError::ReferenceError(
                                        "cannot assign lexical variable before initialization"
                                            .into(),
                                    ))
                                );
                            }
                            self.heap.write_barrier(val);
                            self.heap.upvalues.get_mut(uv_id.0).state = UpvalueState::Closed(val);
                        }
                    }
                }
                OpCode::CloseUpvalues => {
                    self.close_upvalues_from(reg_base + inst.bx() as usize);
                }
                OpCode::GetGlobal => {
                    let Constant::Atom(atom) =
                        self.heap.protos[proto_id as usize].constants[inst.bx() as usize]
                    else {
                        unreachable!("GetGlobal expects atom constant");
                    };
                    if let Some(binding) = self.realms[realm.0 as usize]
                        .global_lexicals
                        .get(&atom)
                        .copied()
                    {
                        if binding.value.is_tdz() {
                            let name = self.atoms.get(atom).to_string();
                            try_vm!(
                                realm,
                                Err(VmError::ReferenceError(format!(
                                    "cannot access '{name}' before initialization"
                                )))
                            );
                        }
                        self.regs[reg_base + a] = binding.value;
                    } else {
                        let global_obj = self.realms[realm.0 as usize].global_object;
                        if self.heap.has_property(global_obj, atom.into()) {
                            let val = try_vm!(
                                realm,
                                self.get_object_prop_with_getter(realm, global_obj, atom.into())
                            );
                            self.regs[reg_base + a] = val;
                        } else {
                            let name = self.atoms.get(atom).to_string();
                            try_vm!(
                                realm,
                                Err(VmError::ReferenceError(format!("{name} is not defined")))
                            );
                        }
                    }
                }
                OpCode::GetGlobalOrUndef => {
                    let Constant::Atom(atom) =
                        self.heap.protos[proto_id as usize].constants[inst.bx() as usize]
                    else {
                        unreachable!("GetGlobalOrUndef expects atom constant");
                    };
                    if let Some(binding) = self.realms[realm.0 as usize]
                        .global_lexicals
                        .get(&atom)
                        .copied()
                    {
                        if binding.value.is_tdz() {
                            let name = self.atoms.get(atom).to_string();
                            try_vm!(
                                realm,
                                Err(VmError::ReferenceError(format!(
                                    "cannot access '{name}' before initialization"
                                )))
                            );
                        }
                        self.regs[reg_base + a] = binding.value;
                    } else {
                        let global_obj = self.realms[realm.0 as usize].global_object;
                        if self.heap.has_property(global_obj, atom.into()) {
                            let val = try_vm!(
                                realm,
                                self.get_object_prop_with_getter(realm, global_obj, atom.into())
                            );
                            self.regs[reg_base + a] = val;
                        } else {
                            self.regs[reg_base + a] = JsValue::UNDEFINED;
                        }
                    }
                }
                OpCode::DeclareGlobalVar => {
                    let Constant::Atom(atom) =
                        self.heap.protos[proto_id as usize].constants[inst.bx() as usize]
                    else {
                        unreachable!("DeclareGlobalVar expects atom constant");
                    };
                    if self.realms[realm.0 as usize]
                        .global_lexicals
                        .contains_key(&atom)
                    {
                        let name = self.atoms.get(atom).to_string();
                        try_vm!(
                            realm,
                            Err(VmError::SyntaxError(format!(
                                "Identifier '{name}' has already been declared"
                            )))
                        );
                    }
                    let global_obj = self.realms[realm.0 as usize].global_object;
                    if !self.heap.has_own_property(global_obj, atom.into()) {
                        if self.heap.is_extensible(global_obj) {
                            self.heap.set_own_property_with_flags(
                                global_obj,
                                atom.into(),
                                JsValue::UNDEFINED,
                                PropertyFlags::GLOBAL_VAR,
                            );
                        } else {
                            let name = self.atoms.get(atom).to_string();
                            try_vm!(
                                realm,
                                Err(VmError::SyntaxError(format!(
                                    "Cannot declare global variable '{name}'"
                                )))
                            );
                        }
                    }
                }
                OpCode::DeclareGlobalLexical => {
                    let Constant::Atom(atom) =
                        self.heap.protos[proto_id as usize].constants[inst.bx() as usize]
                    else {
                        unreachable!("DeclareGlobalLexical expects atom constant");
                    };
                    let is_const = inst.a() != 0;
                    let name = self.atoms.get(atom).to_string();
                    if self.realms[realm.0 as usize]
                        .global_lexicals
                        .contains_key(&atom)
                    {
                        try_vm!(
                            realm,
                            Err(VmError::SyntaxError(format!(
                                "Identifier '{name}' has already been declared"
                            )))
                        );
                    }
                    let global_obj = self.realms[realm.0 as usize].global_object;
                    if let Some((_, flags)) =
                        self.heap.lookup_own_property_entry(global_obj, atom.into())
                    {
                        if !flags.is_configurable() {
                            try_vm!(
                                realm,
                                Err(VmError::SyntaxError(format!(
                                    "Identifier '{name}' has already been declared"
                                )))
                            );
                        }
                    }
                    self.realms[realm.0 as usize].global_lexicals.insert(
                        atom,
                        GlobalLexicalBinding {
                            value: JsValue::TDZ,
                            is_const,
                        },
                    );
                }
                OpCode::InitGlobalLexical => {
                    let Constant::Atom(atom) =
                        self.heap.protos[proto_id as usize].constants[inst.bx() as usize]
                    else {
                        unreachable!("InitGlobalLexical expects atom constant");
                    };
                    let val = self.regs[reg_base + a];
                    self.heap.write_barrier(val);
                    let realm_data = &mut self.realms[realm.0 as usize];
                    if let Some(binding) = realm_data.global_lexicals.get_mut(&atom) {
                        binding.value = val;
                    } else {
                        realm_data.global_lexicals.insert(
                            atom,
                            GlobalLexicalBinding {
                                value: val,
                                is_const: false,
                            },
                        );
                    }
                }
                OpCode::SetGlobal => {
                    let Constant::Atom(atom) =
                        self.heap.protos[proto_id as usize].constants[inst.bx() as usize]
                    else {
                        unreachable!("SetGlobal expects atom constant");
                    };
                    let val = self.regs[reg_base + a];
                    if let Some(binding) = self.realms[realm.0 as usize]
                        .global_lexicals
                        .get(&atom)
                        .copied()
                    {
                        if binding.value.is_tdz() {
                            let name = self.atoms.get(atom).to_string();
                            try_vm!(
                                realm,
                                Err(VmError::ReferenceError(format!(
                                    "cannot access '{name}' before initialization"
                                )))
                            );
                        }
                        if binding.is_const {
                            let name = self.atoms.get(atom).to_string();
                            try_vm!(
                                realm,
                                Err(VmError::TypeError(format!(
                                    "Assignment to constant variable '{name}'"
                                )))
                            );
                        }
                        self.heap.write_barrier(val);
                        if let Some(binding) =
                            self.realms[realm.0 as usize].global_lexicals.get_mut(&atom)
                        {
                            binding.value = val;
                        }
                    } else {
                        let strict = self.heap.protos[proto_id as usize].is_strict;
                        let global_obj = self.realms[realm.0 as usize].global_object;
                        if strict && !self.heap.has_property(global_obj, atom.into()) {
                            let name = self.atoms.get(atom).to_string();
                            try_vm!(
                                realm,
                                Err(VmError::ReferenceError(format!("{name} is not defined")))
                            );
                        }
                        try_vm!(
                            realm,
                            self.set_object_prop_with_setter_checked(
                                realm,
                                global_obj,
                                atom.into(),
                                val,
                                strict,
                            )
                        );
                    }
                }
                OpCode::Closure => {
                    try_vm!(realm, self.gc_safepoint());
                    let nested_proto_id =
                        self.heap.protos[proto_id as usize].nested_protos[inst.bx() as usize];
                    let nested_is_arrow = self.heap.protos[nested_proto_id as usize].is_arrow;
                    let uv_descs = self.heap.protos[nested_proto_id as usize].upvalues.clone();
                    let mut uvs = Vec::with_capacity(uv_descs.len());
                    for desc in uv_descs {
                        if desc.is_local {
                            let uv = self.capture_upvalue(reg_base + desc.index as usize);
                            uvs.push(uv);
                        } else {
                            let uv = self.frames[frame_idx].upvalues[desc.index as usize];
                            uvs.push(uv);
                        }
                    }
                    let arrow_capture = if nested_is_arrow {
                        let def_this = self.frame_this_value(frame_idx);
                        let def_cell = self.frames[frame_idx].this_cell;
                        let def_super_init = self.frames[frame_idx].super_init_cell;
                        let def_placeholder = self.frames[frame_idx].this_placeholder_cell;
                        let def_new_target = self.frames[frame_idx].new_target;
                        let (home_object, super_owner) =
                            match self.frames[frame_idx].func_val.as_function() {
                                Some(def_fid) => {
                                    let def_proto_id = self.heap.functions.get(def_fid.0).proto_id;
                                    let def_is_arrow =
                                        self.heap.protos[def_proto_id as usize].is_arrow;
                                    let func = self.heap.functions.get(def_fid.0);
                                    let home = func.home_object;
                                    let owner = if def_is_arrow {
                                        func.lexical_super_owner
                                    } else {
                                        Some(def_fid)
                                    };
                                    (home, owner)
                                }
                                None => (None, None),
                            };
                        Some((
                            def_this,
                            def_cell,
                            def_super_init,
                            def_placeholder,
                            def_new_target,
                            home_object,
                            super_owner,
                        ))
                    } else {
                        None
                    };
                    let fn_id = self.heap.alloc_function(nested_proto_id, uvs, realm);
                    if let Some((
                        def_this,
                        def_cell,
                        def_super_init,
                        def_placeholder,
                        def_new_target,
                        home_object,
                        super_owner,
                    )) = arrow_capture
                    {
                        let lexical_this = match def_cell {
                            Some(cell) => LexicalThis::Cell(cell),
                            None => LexicalThis::Value(def_this),
                        };
                        {
                            let func = self.heap.functions.get_mut(fn_id.0);
                            func.home_object = home_object;
                            func.lexical_this = Some(lexical_this);
                            func.lexical_new_target = def_new_target;
                            func.lexical_super_owner = super_owner;
                            func.lexical_super_init = def_super_init;
                            func.lexical_this_placeholder = def_placeholder;
                        }
                        self.heap.write_barrier(def_new_target);
                        if let LexicalThis::Value(v) = lexical_this {
                            self.heap.write_barrier(v);
                        }
                        if let Some(home) = home_object {
                            self.heap.write_barrier(JsValue::from_object(home));
                        }
                    }
                    self.regs[reg_base + a] = JsValue::from_function(fn_id);
                }
                OpCode::Add => {
                    let mut lhs = self.regs[reg_base + inst.b() as usize];
                    let mut rhs = self.regs[reg_base + inst.c() as usize];
                    if Self::is_object_like(lhs) {
                        lhs = try_vm!(realm, self.to_primitive(realm, lhs, "default"));
                    }
                    if Self::is_object_like(rhs) {
                        rhs = try_vm!(realm, self.to_primitive(realm, rhs, "default"));
                    }
                    if lhs.is_string() || rhs.is_string() {
                        if lhs.is_symbol() || rhs.is_symbol() {
                            try_vm!(
                                realm,
                                Err(VmError::TypeError(
                                    "Cannot convert a Symbol value to a string".into(),
                                ))
                            );
                        }
                        let ls: Vec<u16> = match crate::string::js_string_utf16(self, lhs) {
                            Some(units) => units,
                            None => self.format_value(lhs).encode_utf16().collect(),
                        };
                        let rs: Vec<u16> = match crate::string::js_string_utf16(self, rhs) {
                            Some(units) => units,
                            None => self.format_value(rhs).encode_utf16().collect(),
                        };
                        let mut combined = Vec::with_capacity(ls.len() + rs.len());
                        combined.extend_from_slice(&ls);
                        combined.extend_from_slice(&rs);
                        let val = crate::string::alloc_js_string_utf16(self, &combined);
                        self.regs[reg_base + a] = val;
                    } else if let (Some(x), Some(y)) = (lhs.as_bigint(), rhs.as_bigint()) {
                        let sum = self.heap.bigints.get(x.0).add(self.heap.bigints.get(y.0));
                        self.regs[reg_base + a] = self.alloc_bigint_value(sum);
                    } else if lhs.is_bigint() || rhs.is_bigint() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot mix BigInt and other types, use explicit conversions"
                                    .into(),
                            ))
                        );
                    } else if lhs.is_symbol() || rhs.is_symbol() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot convert a Symbol value to a number".into(),
                            ))
                        );
                    } else if let (Some(x), Some(y)) = (lhs.as_int32(), rhs.as_int32()) {
                        let sum = (x as i64) + (y as i64);
                        if let Ok(i) = i32::try_from(sum) {
                            self.regs[reg_base + a] = JsValue::from_int32(i);
                        } else {
                            self.regs[reg_base + a] = JsValue::from_f64(sum as f64);
                        }
                    } else {
                        let res = to_number_strict(self, lhs) + to_number_strict(self, rhs);
                        self.regs[reg_base + a] = JsValue::from_number(res);
                    }
                }
                OpCode::Sub => {
                    let mut lhs = self.regs[reg_base + inst.b() as usize];
                    let mut rhs = self.regs[reg_base + inst.c() as usize];
                    if Self::is_object_like(lhs) {
                        lhs = try_vm!(realm, self.to_primitive(realm, lhs, "number"));
                    }
                    if Self::is_object_like(rhs) {
                        rhs = try_vm!(realm, self.to_primitive(realm, rhs, "number"));
                    }
                    if let (Some(x), Some(y)) = (lhs.as_bigint(), rhs.as_bigint()) {
                        let diff = self.heap.bigints.get(x.0).sub(self.heap.bigints.get(y.0));
                        self.regs[reg_base + a] = self.alloc_bigint_value(diff);
                    } else if lhs.is_bigint() || rhs.is_bigint() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot mix BigInt and other types".into()
                            ))
                        );
                    } else {
                        self.regs[reg_base + a] = numeric_sub(self, lhs, rhs);
                    }
                }
                OpCode::Mul => {
                    let mut lhs = self.regs[reg_base + inst.b() as usize];
                    let mut rhs = self.regs[reg_base + inst.c() as usize];
                    if Self::is_object_like(lhs) {
                        lhs = try_vm!(realm, self.to_primitive(realm, lhs, "number"));
                    }
                    if Self::is_object_like(rhs) {
                        rhs = try_vm!(realm, self.to_primitive(realm, rhs, "number"));
                    }
                    if let (Some(x), Some(y)) = (lhs.as_bigint(), rhs.as_bigint()) {
                        let prod = self.heap.bigints.get(x.0).mul(self.heap.bigints.get(y.0));
                        self.regs[reg_base + a] = self.alloc_bigint_value(prod);
                    } else if lhs.is_bigint() || rhs.is_bigint() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot mix BigInt and other types".into()
                            ))
                        );
                    } else {
                        self.regs[reg_base + a] = numeric_mul(self, lhs, rhs);
                    }
                }
                OpCode::Div => {
                    let mut lhs = self.regs[reg_base + inst.b() as usize];
                    let mut rhs = self.regs[reg_base + inst.c() as usize];
                    if Self::is_object_like(lhs) {
                        lhs = try_vm!(realm, self.to_primitive(realm, lhs, "number"));
                    }
                    if Self::is_object_like(rhs) {
                        rhs = try_vm!(realm, self.to_primitive(realm, rhs, "number"));
                    }
                    if let (Some(x), Some(y)) = (lhs.as_bigint(), rhs.as_bigint()) {
                        let (q, _) = try_vm!(
                            realm,
                            self.heap
                                .bigints
                                .get(x.0)
                                .div_rem(self.heap.bigints.get(y.0))
                                .map_err(VmError::RangeError)
                        );
                        self.regs[reg_base + a] = self.alloc_bigint_value(q);
                    } else if lhs.is_bigint() || rhs.is_bigint() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot mix BigInt and other types".into()
                            ))
                        );
                    } else {
                        let res = to_number_strict(self, lhs) / to_number_strict(self, rhs);
                        self.regs[reg_base + a] = JsValue::from_number(res);
                    }
                }
                OpCode::Mod => {
                    let mut lhs = self.regs[reg_base + inst.b() as usize];
                    let mut rhs = self.regs[reg_base + inst.c() as usize];
                    if Self::is_object_like(lhs) {
                        lhs = try_vm!(realm, self.to_primitive(realm, lhs, "number"));
                    }
                    if Self::is_object_like(rhs) {
                        rhs = try_vm!(realm, self.to_primitive(realm, rhs, "number"));
                    }
                    if let (Some(x), Some(y)) = (lhs.as_bigint(), rhs.as_bigint()) {
                        let (_, r) = try_vm!(
                            realm,
                            self.heap
                                .bigints
                                .get(x.0)
                                .div_rem(self.heap.bigints.get(y.0))
                                .map_err(VmError::RangeError)
                        );
                        self.regs[reg_base + a] = self.alloc_bigint_value(r);
                    } else if lhs.is_bigint() || rhs.is_bigint() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot mix BigInt and other types".into()
                            ))
                        );
                    } else if let (Some(x), Some(y)) = (lhs.as_int32(), rhs.as_int32()) {
                        if y != 0 && !(x == i32::MIN && y == -1) {
                            self.regs[reg_base + a] = JsValue::from_int32(x % y);
                        } else {
                            self.regs[reg_base + a] = JsValue::from_number((x as f64) % (y as f64));
                        }
                    } else {
                        let res = to_number_strict(self, lhs) % to_number_strict(self, rhs);
                        self.regs[reg_base + a] = JsValue::from_number(res);
                    }
                }
                OpCode::Pow => {
                    let mut lv = self.regs[reg_base + inst.b() as usize];
                    let mut rv = self.regs[reg_base + inst.c() as usize];
                    if Self::is_object_like(lv) {
                        lv = try_vm!(realm, self.to_primitive(realm, lv, "number"));
                    }
                    if Self::is_object_like(rv) {
                        rv = try_vm!(realm, self.to_primitive(realm, rv, "number"));
                    }
                    if let (Some(x), Some(y)) = (lv.as_bigint(), rv.as_bigint()) {
                        let p = try_vm!(
                            realm,
                            self.heap
                                .bigints
                                .get(x.0)
                                .pow(self.heap.bigints.get(y.0))
                                .map_err(VmError::RangeError)
                        );
                        self.regs[reg_base + a] = self.alloc_bigint_value(p);
                    } else if lv.is_bigint() || rv.is_bigint() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot mix BigInt and other types".into()
                            ))
                        );
                    } else {
                        let lhs = to_number_strict(self, lv);
                        let rhs = to_number_strict(self, rv);
                        self.regs[reg_base + a] = JsValue::from_number(lhs.powf(rhs));
                    }
                }
                OpCode::Neg => {
                    let mut v = self.regs[reg_base + inst.b() as usize];
                    if Self::is_object_like(v) {
                        v = try_vm!(realm, self.to_primitive(realm, v, "number"));
                    }
                    if v.is_symbol() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot convert a Symbol value to a number".into(),
                            ))
                        );
                    }
                    if let Some(bi) = v.as_bigint() {
                        let neg = self.heap.bigints.get(bi.0).neg();
                        self.regs[reg_base + a] = self.alloc_bigint_value(neg);
                    } else if let Some(i) = v.as_int32() {
                        if i != 0 && i != i32::MIN {
                            self.regs[reg_base + a] = JsValue::from_int32(-i);
                        } else {
                            self.regs[reg_base + a] = JsValue::from_f64(-(i as f64));
                        }
                    } else {
                        self.regs[reg_base + a] = JsValue::from_f64(-to_number_strict(self, v));
                    }
                }
                OpCode::ToNumber => {
                    let v = self.regs[reg_base + inst.b() as usize];
                    let prim = if Self::is_object_like(v) {
                        try_vm!(realm, self.to_primitive(realm, v, "number"))
                    } else {
                        v
                    };
                    if prim.is_bigint() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot convert a BigInt value to a number".into(),
                            ))
                        );
                    }
                    if prim.is_symbol() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot convert a Symbol value to a number".into(),
                            ))
                        );
                    }
                    self.regs[reg_base + a] = JsValue::from_number(to_number_strict(self, prim));
                }
                OpCode::ToString => {
                    let v = self.regs[reg_base + inst.b() as usize];
                    let prim = if Self::is_object_like(v) {
                        try_vm!(realm, self.to_primitive(realm, v, "string"))
                    } else {
                        v
                    };
                    if prim.is_symbol() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot convert a Symbol value to a string".into(),
                            ))
                        );
                    }
                    let out = if prim.is_string() {
                        prim
                    } else {
                        let s = self.format_value(prim);
                        self.alloc_string_value(&s)
                    };
                    self.regs[reg_base + a] = out;
                }
                OpCode::ToPropertyKey => {
                    let v = self.regs[reg_base + inst.b() as usize];
                    let out = try_vm!(realm, self.convert_to_property_key(realm, v));
                    self.regs[reg_base + a] = out;
                }
                OpCode::Not => {
                    let v = self.regs[reg_base + inst.b() as usize];
                    self.regs[reg_base + a] = JsValue::from_bool(!self.is_truthy(v));
                }
                OpCode::BitNot => {
                    let v = self.regs[reg_base + inst.b() as usize];
                    if let Some(bi) = v.as_bigint() {
                        let out = self.heap.bigints.get(bi.0).bit_not();
                        self.regs[reg_base + a] = self.alloc_bigint_value(out);
                    } else {
                        let x = to_int32(self, v);
                        self.regs[reg_base + a] = JsValue::from_int32(!x);
                    }
                }
                OpCode::BitAnd => {
                    let lhs = self.regs[reg_base + inst.b() as usize];
                    let rhs = self.regs[reg_base + inst.c() as usize];
                    if let (Some(lx), Some(ry)) = (lhs.as_bigint(), rhs.as_bigint()) {
                        let out = self
                            .heap
                            .bigints
                            .get(lx.0)
                            .bit_and(self.heap.bigints.get(ry.0));
                        self.regs[reg_base + a] = self.alloc_bigint_value(out);
                    } else if lhs.is_bigint() || rhs.is_bigint() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot mix BigInt and other types".into()
                            ))
                        );
                    } else {
                        let x = to_int32(self, lhs);
                        let y = to_int32(self, rhs);
                        self.regs[reg_base + a] = JsValue::from_int32(x & y);
                    }
                }
                OpCode::BitOr => {
                    let lhs = self.regs[reg_base + inst.b() as usize];
                    let rhs = self.regs[reg_base + inst.c() as usize];
                    if let (Some(lx), Some(ry)) = (lhs.as_bigint(), rhs.as_bigint()) {
                        let out = self
                            .heap
                            .bigints
                            .get(lx.0)
                            .bit_or(self.heap.bigints.get(ry.0));
                        self.regs[reg_base + a] = self.alloc_bigint_value(out);
                    } else if lhs.is_bigint() || rhs.is_bigint() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot mix BigInt and other types".into()
                            ))
                        );
                    } else {
                        let x = to_int32(self, lhs);
                        let y = to_int32(self, rhs);
                        self.regs[reg_base + a] = JsValue::from_int32(x | y);
                    }
                }
                OpCode::BitXor => {
                    let lhs = self.regs[reg_base + inst.b() as usize];
                    let rhs = self.regs[reg_base + inst.c() as usize];
                    if let (Some(lx), Some(ry)) = (lhs.as_bigint(), rhs.as_bigint()) {
                        let out = self
                            .heap
                            .bigints
                            .get(lx.0)
                            .bit_xor(self.heap.bigints.get(ry.0));
                        self.regs[reg_base + a] = self.alloc_bigint_value(out);
                    } else if lhs.is_bigint() || rhs.is_bigint() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot mix BigInt and other types".into()
                            ))
                        );
                    } else {
                        let x = to_int32(self, lhs);
                        let y = to_int32(self, rhs);
                        self.regs[reg_base + a] = JsValue::from_int32(x ^ y);
                    }
                }
                OpCode::Shl => {
                    let lhs = self.regs[reg_base + inst.b() as usize];
                    let rhs = self.regs[reg_base + inst.c() as usize];
                    if let (Some(lx), Some(ry)) = (lhs.as_bigint(), rhs.as_bigint()) {
                        let out = try_vm!(
                            realm,
                            self.heap
                                .bigints
                                .get(lx.0)
                                .shl(self.heap.bigints.get(ry.0))
                                .map_err(VmError::RangeError)
                        );
                        self.regs[reg_base + a] = self.alloc_bigint_value(out);
                    } else if lhs.is_bigint() || rhs.is_bigint() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot mix BigInt and other types".into()
                            ))
                        );
                    } else {
                        let x = to_int32(self, lhs);
                        let y = (to_int32(self, rhs) as u32) & 0x1F;
                        self.regs[reg_base + a] = JsValue::from_int32(x.wrapping_shl(y));
                    }
                }
                OpCode::Shr => {
                    let lhs = self.regs[reg_base + inst.b() as usize];
                    let rhs = self.regs[reg_base + inst.c() as usize];
                    if let (Some(lx), Some(ry)) = (lhs.as_bigint(), rhs.as_bigint()) {
                        let out = try_vm!(
                            realm,
                            self.heap
                                .bigints
                                .get(lx.0)
                                .shr(self.heap.bigints.get(ry.0))
                                .map_err(VmError::RangeError)
                        );
                        self.regs[reg_base + a] = self.alloc_bigint_value(out);
                    } else if lhs.is_bigint() || rhs.is_bigint() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot mix BigInt and other types".into()
                            ))
                        );
                    } else {
                        let x = to_int32(self, lhs);
                        let y = (to_int32(self, rhs) as u32) & 0x1F;
                        self.regs[reg_base + a] = JsValue::from_int32(x.wrapping_shr(y));
                    }
                }
                OpCode::UShr => {
                    let lhs = self.regs[reg_base + inst.b() as usize];
                    let rhs = self.regs[reg_base + inst.c() as usize];
                    if lhs.is_bigint() || rhs.is_bigint() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "BigInts have no unsigned right shift, use >> instead".into(),
                            ))
                        );
                    }
                    let x = to_int32(self, lhs) as u32;
                    let y = (to_int32(self, rhs) as u32) & 0x1F;
                    self.regs[reg_base + a] = JsValue::from_number(x.wrapping_shr(y) as f64);
                }
                OpCode::TypeOf => {
                    let v = self.regs[reg_base + inst.b() as usize];
                    let atom = if self.is_html_dda(v) {
                        AtomId::UNDEFINED
                    } else if v.is_host_object() && self.is_callable_value(v) {
                        AtomId::FUNCTION
                    } else {
                        v.typeof_atom()
                    };
                    let s = self.atoms.get(atom);
                    self.regs[reg_base + a] = JsValue::try_from_inline_ascii(s)
                        .unwrap_or_else(|| JsValue::from_atom_str(atom));
                }
                OpCode::StrictEq => {
                    let lhs = self.regs[reg_base + inst.b() as usize];
                    let rhs = self.regs[reg_base + inst.c() as usize];
                    self.regs[reg_base + a] = JsValue::from_bool(self.strict_eq(lhs, rhs));
                }
                OpCode::StrictNotEq => {
                    let lhs = self.regs[reg_base + inst.b() as usize];
                    let rhs = self.regs[reg_base + inst.c() as usize];
                    self.regs[reg_base + a] = JsValue::from_bool(!self.strict_eq(lhs, rhs));
                }
                OpCode::Eq | OpCode::NotEq => {
                    let mut lhs = self.regs[reg_base + inst.b() as usize];
                    let mut rhs = self.regs[reg_base + inst.c() as usize];
                    let lhs_obj = Self::is_object_like(lhs);
                    let rhs_obj = Self::is_object_like(rhs);
                    if !lhs.is_nullish() && !rhs.is_nullish() {
                        if lhs_obj && !rhs_obj {
                            lhs = try_vm!(realm, self.to_primitive(realm, lhs, "default"));
                        } else if rhs_obj && !lhs_obj {
                            rhs = try_vm!(realm, self.to_primitive(realm, rhs, "default"));
                        }
                    }
                    let eq = self.abstract_eq(lhs, rhs);
                    self.regs[reg_base + a] =
                        JsValue::from_bool(if op == OpCode::Eq { eq } else { !eq });
                }
                OpCode::Lt => {
                    let mut lhs = self.regs[reg_base + inst.b() as usize];
                    let mut rhs = self.regs[reg_base + inst.c() as usize];
                    if Self::is_object_like(lhs) {
                        lhs = try_vm!(realm, self.to_primitive(realm, lhs, "number"));
                    }
                    if Self::is_object_like(rhs) {
                        rhs = try_vm!(realm, self.to_primitive(realm, rhs, "number"));
                    }
                    self.regs[reg_base + a] = JsValue::from_bool(self.compare_lt(lhs, rhs));
                }
                OpCode::Le => {
                    let mut lhs = self.regs[reg_base + inst.b() as usize];
                    let mut rhs = self.regs[reg_base + inst.c() as usize];
                    if Self::is_object_like(lhs) {
                        lhs = try_vm!(realm, self.to_primitive(realm, lhs, "number"));
                    }
                    if Self::is_object_like(rhs) {
                        rhs = try_vm!(realm, self.to_primitive(realm, rhs, "number"));
                    }
                    self.regs[reg_base + a] = JsValue::from_bool(self.compare_le(lhs, rhs));
                }
                OpCode::Gt => {
                    let mut lhs = self.regs[reg_base + inst.b() as usize];
                    let mut rhs = self.regs[reg_base + inst.c() as usize];
                    if Self::is_object_like(lhs) {
                        lhs = try_vm!(realm, self.to_primitive(realm, lhs, "number"));
                    }
                    if Self::is_object_like(rhs) {
                        rhs = try_vm!(realm, self.to_primitive(realm, rhs, "number"));
                    }
                    self.regs[reg_base + a] = JsValue::from_bool(self.compare_lt(rhs, lhs));
                }
                OpCode::Ge => {
                    let mut lhs = self.regs[reg_base + inst.b() as usize];
                    let mut rhs = self.regs[reg_base + inst.c() as usize];
                    if Self::is_object_like(lhs) {
                        lhs = try_vm!(realm, self.to_primitive(realm, lhs, "number"));
                    }
                    if Self::is_object_like(rhs) {
                        rhs = try_vm!(realm, self.to_primitive(realm, rhs, "number"));
                    }
                    self.regs[reg_base + a] = JsValue::from_bool(self.compare_le(rhs, lhs));
                }
                OpCode::In => {
                    let key_val = self.regs[reg_base + inst.b() as usize];
                    let obj_val = self.regs[reg_base + inst.c() as usize];
                    let key = self.value_to_prop_key(key_val);
                    let found = try_vm!(realm, self.has_property_value(realm, obj_val, key));
                    self.regs[reg_base + a] = JsValue::from_bool(found);
                }
                OpCode::InstanceOf => {
                    let lhs = self.regs[reg_base + inst.b() as usize];
                    let rhs = self.regs[reg_base + inst.c() as usize];
                    if !self.is_callable_value(rhs) {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Right-hand side of 'instanceof' is not callable".into()
                            ))
                        );
                    }
                    let target_proto = match try_vm!(realm, self.get_ctor_prototype(realm, rhs)) {
                        Some(proto_id) => Some(proto_id),
                        None => {
                            try_vm!(
                                realm,
                                Err::<Option<ObjectId>, VmError>(VmError::TypeError(
                                    "Function has non-object prototype in instanceof check".into()
                                ))
                            );
                            None
                        }
                    };
                    let result = match (
                        lhs.as_object(),
                        lhs.as_array(),
                        lhs.as_host_object(),
                        target_proto,
                    ) {
                        (Some(obj_id), _, _, Some(proto_id)) => {
                            self.is_in_proto_chain(obj_id, proto_id)
                        }
                        (_, Some(arr_id), _, Some(proto_id)) => {
                            if let Some(backing) = self.heap.arrays.get(arr_id.0).props {
                                self.is_in_proto_chain(backing, proto_id)
                            } else {
                                let arr_proto = self.realms[realm.0 as usize].array_proto;
                                arr_proto == proto_id || self.is_in_proto_chain(arr_proto, proto_id)
                            }
                        }
                        (_, _, Some(host_id), Some(proto_id)) => {
                            match self.host_prototype(realm, host_id) {
                                Some(p) => p == proto_id || self.is_in_proto_chain(p, proto_id),
                                None => false,
                            }
                        }
                        (_, _, _, Some(proto_id)) if lhs.is_function() => {
                            let fn_proto = self.realms[realm.0 as usize].function_proto;
                            fn_proto == proto_id || self.is_in_proto_chain(fn_proto, proto_id)
                        }
                        _ => false,
                    };
                    self.regs[reg_base + a] = JsValue::from_bool(result);
                }
                OpCode::NewObject => {
                    try_vm!(realm, self.gc_safepoint());
                    let proto = self.realms[realm.0 as usize].object_proto;
                    let obj = self.heap.alloc_object(Some(proto));
                    self.regs[reg_base + a] = JsValue::from_object(obj);
                }
                OpCode::NewArray => {
                    try_vm!(realm, self.gc_safepoint());
                    let start = reg_base + inst.b() as usize;
                    let count = inst.c() as usize;
                    let raw = self.regs[start..start + count].to_vec();
                    let mut elems = Vec::with_capacity(count);
                    let mut holes = Vec::new();
                    for (i, value) in raw.into_iter().enumerate() {
                        if value.is_tdz() {
                            if holes.is_empty() {
                                holes.resize(i, false);
                            }
                            holes.push(true);
                            elems.push(JsValue::UNDEFINED);
                        } else {
                            if !holes.is_empty() {
                                holes.push(false);
                            }
                            elems.push(value);
                        }
                    }
                    let arr = self.heap.alloc_array_with_holes(elems, holes);
                    self.regs[reg_base + a] = JsValue::from_array(arr);
                }
                OpCode::WithHasBinding => {
                    let extra = self.heap.protos[proto_id as usize].code[pc + 1];
                    self.frames[frame_idx].pc = pc + 2;
                    let const_idx = extra.prop_const_idx() as usize;
                    let Constant::Atom(name) =
                        self.heap.protos[proto_id as usize].constants[const_idx]
                    else {
                        unreachable!("WithHasBinding expects atom constant");
                    };
                    let obj_val = self.regs[reg_base + inst.b() as usize];
                    let found = try_vm!(realm, self.with_has_binding(realm, obj_val, name));
                    self.regs[reg_base + a] = JsValue::from_bool(found);
                }
                OpCode::WithGetBindingValue => {
                    let extra = self.heap.protos[proto_id as usize].code[pc + 1];
                    self.frames[frame_idx].pc = pc + 2;
                    let const_idx = extra.prop_const_idx() as usize;
                    let Constant::Atom(name) =
                        self.heap.protos[proto_id as usize].constants[const_idx]
                    else {
                        unreachable!("WithGetBindingValue expects atom constant");
                    };
                    let obj_val = self.regs[reg_base + inst.b() as usize];
                    let exists = try_vm!(
                        realm,
                        self.has_property_value(realm, obj_val, PropKey::Atom(name))
                    );
                    if !exists {
                        let strict = self.heap.protos[proto_id as usize].is_strict;
                        if strict {
                            let name_text = self.atoms.get(name).to_string();
                            try_vm!(
                                realm,
                                Err(VmError::ReferenceError(format!(
                                    "{name_text} is not defined"
                                )))
                            );
                        }
                        self.regs[reg_base + a] = JsValue::UNDEFINED;
                    } else {
                        let val = try_vm!(
                            realm,
                            self.get_value_prop_with_getter_key(
                                realm,
                                obj_val,
                                PropKey::Atom(name)
                            )
                        );
                        self.regs[reg_base + a] = val;
                    }
                }
                OpCode::WithSetBindingValue => {
                    let extra = self.heap.protos[proto_id as usize].code[pc + 1];
                    self.frames[frame_idx].pc = pc + 2;
                    let const_idx = extra.prop_const_idx() as usize;
                    let ic_slot = extra.prop_ic_slot() as usize;
                    let Constant::Atom(name) =
                        self.heap.protos[proto_id as usize].constants[const_idx]
                    else {
                        unreachable!("WithSetBindingValue expects atom constant");
                    };
                    let obj_val = self.regs[reg_base + a];
                    let val = self.regs[reg_base + inst.b() as usize];
                    let exists = try_vm!(
                        realm,
                        self.has_property_value(realm, obj_val, PropKey::Atom(name))
                    );
                    let strict = self.heap.protos[proto_id as usize].is_strict;
                    if !exists && strict {
                        let name_text = self.atoms.get(name).to_string();
                        try_vm!(
                            realm,
                            Err(VmError::ReferenceError(format!(
                                "{name_text} is not defined"
                            )))
                        );
                    }
                    try_vm!(
                        realm,
                        self.eval_set_prop(realm, proto_id, ic_slot, obj_val, name, val)
                    );
                }
                OpCode::GetProp => {
                    let extra = self.heap.protos[proto_id as usize].code[pc + 1];
                    self.frames[frame_idx].pc = pc + 2;
                    let const_idx = extra.prop_const_idx() as usize;
                    let ic_slot = extra.prop_ic_slot() as usize;
                    let Constant::Atom(key) =
                        self.heap.protos[proto_id as usize].constants[const_idx]
                    else {
                        unreachable!("GetProp expects atom constant");
                    };
                    let obj_val = self.regs[reg_base + inst.b() as usize];
                    let val = try_vm!(
                        realm,
                        self.eval_get_prop(realm, proto_id, ic_slot, obj_val, key)
                    );
                    self.regs[reg_base + a] = val;
                }
                OpCode::SetProp => {
                    let extra = self.heap.protos[proto_id as usize].code[pc + 1];
                    self.frames[frame_idx].pc = pc + 2;
                    let const_idx = extra.prop_const_idx() as usize;
                    let ic_slot = extra.prop_ic_slot() as usize;
                    let Constant::Atom(key) =
                        self.heap.protos[proto_id as usize].constants[const_idx]
                    else {
                        unreachable!("SetProp expects atom constant");
                    };
                    let obj_val = self.regs[reg_base + a];
                    let val = self.regs[reg_base + inst.b() as usize];
                    try_vm!(
                        realm,
                        self.eval_set_prop(realm, proto_id, ic_slot, obj_val, key, val)
                    );
                }
                OpCode::GetElem => {
                    let obj_val = self.regs[reg_base + inst.b() as usize];
                    let key_val = self.regs[reg_base + inst.c() as usize];
                    let val = try_vm!(realm, self.eval_get_elem(realm, obj_val, key_val));
                    self.regs[reg_base + a] = val;
                }
                OpCode::SetElem => {
                    let obj_val = self.regs[reg_base + a];
                    let key_val = self.regs[reg_base + inst.b() as usize];
                    let val = self.regs[reg_base + inst.c() as usize];
                    let strict = self.heap.protos[proto_id as usize].is_strict;
                    try_vm!(
                        realm,
                        self.eval_set_elem(realm, obj_val, key_val, val, strict)
                    );
                }
                OpCode::DeleteGlobal => {
                    let Constant::Atom(key) =
                        self.heap.protos[proto_id as usize].constants[inst.bx() as usize]
                    else {
                        unreachable!("DeleteGlobal expects atom constant");
                    };
                    let strict = self.heap.protos[proto_id as usize].is_strict;
                    let ok = if self.realms[realm.0 as usize]
                        .global_lexicals
                        .contains_key(&key)
                    {
                        false
                    } else {
                        let global_obj = self.realms[realm.0 as usize].global_object;
                        self.heap.delete_own_property(global_obj, key.into())
                    };
                    if !ok && strict {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot delete non-configurable property".into()
                            ))
                        );
                    }
                    self.regs[reg_base + a] = JsValue::from_bool(ok);
                }
                OpCode::DeleteProp => {
                    let Constant::Atom(key) =
                        self.heap.protos[proto_id as usize].constants[inst.bx() as usize]
                    else {
                        unreachable!("DeleteProp expects atom constant");
                    };
                    let strict = self.heap.protos[proto_id as usize].is_strict;
                    let obj_val = self.regs[reg_base + a];
                    let ok = if let Some(obj_id) = obj_val.as_object() {
                        if crate::builtins::proxy_reflect::get_proxy(self, obj_id).is_some() {
                            try_vm!(
                                realm,
                                crate::builtins::proxy_reflect::proxy_delete(
                                    self,
                                    realm,
                                    obj_id,
                                    key.into()
                                )
                            )
                        } else {
                            self.heap.delete_own_property(obj_id, key.into())
                        }
                    } else if let Some(arr_id) = obj_val.as_array() {
                        if self.heap.arrays.get(arr_id.0).frozen || key == AtomId::LENGTH {
                            false
                        } else if let Some(props) = self.heap.arrays.get(arr_id.0).props {
                            self.heap.delete_own_property(props, key.into())
                        } else {
                            true
                        }
                    } else if let Some(fn_id) = obj_val.as_function() {
                        self.delete_function_property(fn_id, key.into())
                    } else if let Some(nf_id) = obj_val.as_native_fn() {
                        self.delete_native_function_property(nf_id, key.into())
                    } else if let Some(host_id) = obj_val.as_host_object() {
                        try_vm!(realm, self.host_delete_property(realm, host_id, key.into()))
                    } else {
                        true
                    };
                    if !ok && strict {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot delete non-configurable property".into()
                            ))
                        );
                    }
                    self.regs[reg_base + a] = JsValue::from_bool(ok);
                }
                OpCode::DeleteElem => {
                    let strict = self.heap.protos[proto_id as usize].is_strict;
                    let obj_val = self.regs[reg_base + inst.b() as usize];
                    let key_val = self.regs[reg_base + inst.c() as usize];
                    let ok = if let Some(obj_id) = obj_val.as_object() {
                        let key = self.value_to_prop_key(key_val);
                        if crate::builtins::proxy_reflect::get_proxy(self, obj_id).is_some() {
                            try_vm!(
                                realm,
                                crate::builtins::proxy_reflect::proxy_delete(
                                    self, realm, obj_id, key
                                )
                            )
                        } else {
                            self.heap.delete_own_property(obj_id, key)
                        }
                    } else if let Some(arr_id) = obj_val.as_array() {
                        if self.heap.arrays.get(arr_id.0).frozen {
                            false
                        } else {
                            let key = self.value_to_prop_key(key_val);
                            if key == PropKey::Atom(AtomId::LENGTH) {
                                false
                            } else {
                                let idx = match key {
                                    PropKey::Atom(atom) => {
                                        crate::heap::parse_canonical_index(self.atoms.get(atom))
                                    }
                                    PropKey::Symbol(_) => None,
                                };
                                if let Some(idx) = idx {
                                    let arr = self.heap.arrays.get_mut(arr_id.0);
                                    if idx < arr.elements.len() {
                                        if arr.is_hole(idx) {
                                            true
                                        } else {
                                            arr.mark_hole(idx);
                                            true
                                        }
                                    } else if let Some(props) = self.heap.arrays.get(arr_id.0).props
                                    {
                                        self.heap.delete_own_property(props, key)
                                    } else {
                                        true
                                    }
                                } else if let Some(props) = self.heap.arrays.get(arr_id.0).props {
                                    self.heap.delete_own_property(props, key)
                                } else {
                                    true
                                }
                            }
                        }
                    } else if let Some(fn_id) = obj_val.as_function() {
                        let key = self.value_to_prop_key(key_val);
                        self.delete_function_property(fn_id, key)
                    } else if let Some(nf_id) = obj_val.as_native_fn() {
                        let key = self.value_to_prop_key(key_val);
                        self.delete_native_function_property(nf_id, key)
                    } else if let Some(host_id) = obj_val.as_host_object() {
                        let key = self.value_to_prop_key(key_val);
                        try_vm!(realm, self.host_delete_property(realm, host_id, key))
                    } else {
                        true
                    };
                    if !ok && strict {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot delete non-configurable property".into()
                            ))
                        );
                    }
                    self.regs[reg_base + a] = JsValue::from_bool(ok);
                }
                OpCode::DefineAccessor => {
                    let extra = self.heap.protos[proto_id as usize].code[pc + 1];
                    self.frames[frame_idx].pc = pc + 2;
                    let obj_val = self.regs[reg_base + a];
                    let key_val = self.regs[reg_base + inst.b() as usize];
                    let fn_val = self.regs[reg_base + inst.c() as usize];
                    let target_obj = self.ensure_define_target(realm, obj_val);
                    if let Some(obj_id) = target_obj {
                        if let Some(fid) = fn_val.as_function() {
                            self.heap.functions.get_mut(fid.0).home_object = Some(obj_id);
                        }
                        let key = self.value_to_prop_key(key_val);
                        if extra.0 == 0 {
                            self.heap.define_accessor(obj_id, key, Some(fn_val), None);
                        } else {
                            self.heap.define_accessor(obj_id, key, None, Some(fn_val));
                        }
                    }
                }
                OpCode::DefineMethod => {
                    let obj_val = self.regs[reg_base + a];
                    let key_val = self.regs[reg_base + inst.b() as usize];
                    let fn_val = self.regs[reg_base + inst.c() as usize];
                    if let Some(obj_id) = self.ensure_define_target(realm, obj_val) {
                        if let Some(fid) = fn_val.as_function() {
                            self.heap.functions.get_mut(fid.0).home_object = Some(obj_id);
                        }
                        let key = self.value_to_prop_key(key_val);
                        self.heap.set_own_property_with_flags(
                            obj_id,
                            key,
                            fn_val,
                            PropertyFlags::BUILTIN_METHOD,
                        );
                    }
                }
                OpCode::CopyProps => {
                    let dst_val = self.regs[reg_base + a];
                    let src_val = self.regs[reg_base + inst.b() as usize];
                    let excluded_sel = inst.c();
                    if let Some(dst_id) = dst_val.as_object() {
                        let root_mark = self.roots.len();
                        self.push_root(dst_val);
                        self.push_root(src_val);
                        let res = (|| -> Result<(), VmError> {
                            if src_val.is_nullish() {
                                return Ok(());
                            }
                            let mut excluded = Vec::new();
                            if excluded_sel != 0 {
                                let excluded_val =
                                    self.regs[reg_base + (excluded_sel - 1) as usize];
                                self.push_root(excluded_val);
                                if let Some(arr_id) = excluded_val.as_array() {
                                    let len = self.heap.arrays.get(arr_id.0).elements.len();
                                    for i in 0..len {
                                        let key_val = self.heap.arrays.get(arr_id.0).elements[i];
                                        excluded.push(self.value_to_prop_key(key_val));
                                    }
                                }
                            }
                            let keys = crate::builtins::proxy_reflect::own_property_keys(
                                self, realm, src_val,
                            )?;
                            for &k in &keys {
                                self.push_root(k);
                            }
                            for k in keys {
                                let key = self.value_to_prop_key(k);
                                if excluded.contains(&key) {
                                    continue;
                                }
                                let Some(desc) = crate::builtins::proxy_reflect::target_own_desc(
                                    self, realm, src_val, key,
                                )?
                                else {
                                    continue;
                                };
                                if !desc.enumerable {
                                    continue;
                                }
                                let v = self.get_value_prop_with_getter_key(realm, src_val, key)?;
                                self.push_root(v);
                                if !self.heap.set_own_property_key(dst_id, key, v) {
                                    return Err(VmError::TypeError(
                                        "Cannot assign property while spreading".into(),
                                    ));
                                }
                            }
                            Ok(())
                        })();
                        self.pop_roots(root_mark);
                        try_vm!(realm, res);
                    }
                }
                OpCode::ForInKeys => {
                    try_vm!(realm, self.gc_safepoint());
                    let obj_val = self.regs[reg_base + inst.b() as usize];
                    let keys = try_vm!(realm, self.for_in_keys(realm, obj_val));
                    self.regs[reg_base + a] = JsValue::from_array(self.heap.alloc_array(keys));
                }
                OpCode::RestArgs => {
                    try_vm!(realm, self.gc_safepoint());
                    let start = inst.b() as usize;
                    let raw = &self.frames[frame_idx].raw_args;
                    let rest = if start < raw.len() {
                        raw[start..].to_vec()
                    } else {
                        Vec::new()
                    };
                    self.regs[reg_base + a] = JsValue::from_array(self.heap.alloc_array(rest));
                }
                OpCode::SpreadPush => {
                    let arr_val = self.regs[reg_base + a];
                    let item = self.regs[reg_base + inst.b() as usize];
                    let is_single = inst.c() != 0;
                    if let Some(arr_id) = arr_val.as_array() {
                        if is_single {
                            if item.is_tdz() {
                                self.heap.arrays.get_mut(arr_id.0).push_hole();
                            } else {
                                self.heap.write_barrier(item);
                                self.heap.arrays.get_mut(arr_id.0).push_present(item);
                            }
                        } else if let Some(src_arr) = item.as_array() {
                            let cloned = self.heap.arrays.get(src_arr.0).elements.clone();
                            for &v in &cloned {
                                self.heap.write_barrier(v);
                            }
                            self.heap.arrays.get_mut(arr_id.0).extend_present(&cloned);
                        } else if item.is_string() {
                            let units =
                                crate::string::js_string_utf16(self, item).unwrap_or_default();
                            let mut i = 0usize;
                            while i < units.len() {
                                let width = crate::string::next_utf16_code_point_width(&units, i);
                                let v = crate::string::alloc_js_string_utf16(
                                    self,
                                    &units[i..i + width],
                                );
                                self.heap.write_barrier(v);
                                self.heap.arrays.get_mut(arr_id.0).push_present(v);
                                i += width;
                            }
                        } else {
                            let iter = try_vm!(realm, self.create_iterator(realm, item));
                            loop {
                                let (v, done) = try_vm!(realm, self.iterator_next(realm, iter));
                                if done {
                                    break;
                                }
                                self.heap.write_barrier(v);
                                self.heap.arrays.get_mut(arr_id.0).push_present(v);
                            }
                        }
                    }
                }
                OpCode::GetIterator => {
                    let iterable = self.regs[reg_base + inst.b() as usize];
                    let iter = try_vm!(realm, self.create_iterator(realm, iterable));
                    self.regs[reg_base + a] = iter;
                }
                OpCode::IteratorNext => {
                    let done_reg = inst.b() as usize;
                    let iter = self.regs[reg_base + inst.c() as usize];
                    match self.iterator_next(realm, iter) {
                        Ok((v, done)) => {
                            self.regs[reg_base + inst.a() as usize] = v;
                            self.regs[reg_base + done_reg] = JsValue::from_bool(done);
                        }
                        Err(err) => {
                            self.regs[reg_base + done_reg] = JsValue::TRUE;
                            try_vm!(realm, Err(err));
                        }
                    }
                }
                OpCode::IteratorClose => {
                    let iter = self.regs[reg_base + inst.b() as usize];
                    let mode = inst.c();
                    let suppress_errors = match mode {
                        0 => false,
                        1 => true,
                        _ => {
                            let completion = self.regs[reg_base + a];
                            self.return_completion_value(completion).is_none()
                        }
                    };
                    match self.close_iterator(realm, iter) {
                        Ok(()) => {}
                        Err(err) if suppress_errors && !matches!(err, VmError::Interrupted) => {}
                        Err(err) => try_vm!(realm, Err(err)),
                    }
                }
                OpCode::GetAsyncIterator => {
                    let iterable = self.regs[reg_base + inst.b() as usize];
                    let iter = try_vm!(realm, self.create_async_iterator(realm, iterable));
                    self.regs[reg_base + a] = iter;
                }
                OpCode::CallIteratorNext => {
                    let iter = self.regs[reg_base + inst.b() as usize];
                    let result = try_vm!(realm, self.call_iterator_next_raw(realm, iter));
                    self.regs[reg_base + a] = result;
                }
                OpCode::RequireObject => {
                    if !Self::is_object_like(self.regs[reg_base + a]) {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "iterator result is not an object".into()
                            ))
                        );
                    }
                }
                OpCode::RequireObjectCoercible => {
                    if self.regs[reg_base + a].is_nullish() {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Cannot destructure null or undefined".into()
                            ))
                        );
                    }
                }
                OpCode::SetClassProto => {
                    let ctor_val = self.regs[reg_base + a];
                    let super_val = self.regs[reg_base + inst.b() as usize];
                    if let Some(ctor_id) = ctor_val.as_function() {
                        let obj_proto = self.realms[realm.0 as usize].object_proto;
                        if super_val.is_null() {
                            let derived_proto = self.heap.ensure_fn_prototype(ctor_id, obj_proto);
                            self.heap.set_object_prototype(derived_proto, None);

                            let derived_backing =
                                self.heap.ensure_fn_backing_object(ctor_id, obj_proto);
                            let fn_proto = self.realms[realm.0 as usize].function_proto;
                            self.heap
                                .set_object_prototype(derived_backing, Some(fn_proto));
                            self.heap.functions.get_mut(ctor_id.0).super_is_null = true;
                        } else {
                            if !self.is_constructor_value(super_val) {
                                try_vm!(
                                    realm,
                                    Err(VmError::TypeError(
                                        "Class extends value is not a constructor or null".into()
                                    ))
                                );
                            }
                            let super_proto =
                                try_vm!(realm, self.get_ctor_prototype(realm, super_val));
                            if let Some(super_proto) = super_proto {
                                let derived_proto =
                                    self.heap.ensure_fn_prototype(ctor_id, obj_proto);
                                self.heap
                                    .set_object_prototype(derived_proto, Some(super_proto));

                                let derived_backing =
                                    self.heap.ensure_fn_backing_object(ctor_id, obj_proto);
                                if let Some(super_backing) =
                                    self.ensure_define_target(realm, super_val)
                                {
                                    self.heap
                                        .set_object_prototype(derived_backing, Some(super_backing));
                                }
                                self.heap.functions.get_mut(ctor_id.0).super_is_null = false;
                            }
                        }
                    }
                }
                OpCode::SetHomeObject => {
                    let fn_val = self.regs[reg_base + a];
                    let target_val = self.regs[reg_base + inst.b() as usize];
                    if let Some(fid) = fn_val.as_function() {
                        if let Some(obj_id) = self.ensure_define_target(realm, target_val) {
                            self.heap.functions.get_mut(fid.0).home_object = Some(obj_id);
                            self.heap.write_barrier(JsValue::from_object(obj_id));
                        }
                    }
                }
                OpCode::GetSuperProp => {
                    let key_val = self.regs[reg_base + inst.b() as usize];
                    let key = self.value_to_prop_key(key_val);
                    let home = self.frames[frame_idx]
                        .func_val
                        .as_function()
                        .and_then(|fid| self.heap.functions.get(fid.0).home_object);
                    let super_proto = home.and_then(|h| {
                        let s = self.heap.objects.get(h.0).shape;
                        self.heap.shapes.get(s).prototype
                    });
                    let receiver = self.frame_this_value(frame_idx);
                    if receiver.is_tdz() {
                        try_vm!(
                            realm,
                            Err(VmError::ReferenceError(
                                "Must call super constructor in derived class before accessing 'this' or returning from derived constructor"
                                    .into()
                            ))
                        );
                    }
                    let val = if let Some(sp) = super_proto {
                        try_vm!(
                            realm,
                            self.get_object_prop_with_receiver(realm, sp, receiver, key)
                        )
                    } else {
                        JsValue::UNDEFINED
                    };
                    self.regs[reg_base + a] = val;
                }
                OpCode::SuperConstruct => {
                    self.tick_fuel()?;
                    let super_already_initialized =
                        self.super_is_initialized(self.frames[frame_idx].super_init_cell);
                    let args_arr = self.regs[reg_base + inst.b() as usize];
                    let args = args_arr
                        .as_array()
                        .map(|aid| self.heap.arrays.get(aid.0).elements.clone())
                        .unwrap_or_default();
                    let cur_fn = self.frames[frame_idx].func_val;
                    let this_val = if let Some(placeholder_cell) =
                        self.frames[frame_idx].this_placeholder_cell
                    {
                        self.upvalue_value(placeholder_cell)
                    } else {
                        self.frame_this_value(frame_idx)
                    };
                    let caller_new_target = self.frames[frame_idx].new_target;
                    let owner_fid = cur_fn.as_function().and_then(|fid| {
                        let proto_id = self.heap.functions.get(fid.0).proto_id;
                        if self.heap.protos[proto_id as usize].is_arrow {
                            self.heap.functions.get(fid.0).lexical_super_owner
                        } else {
                            Some(fid)
                        }
                    });
                    if owner_fid.is_some_and(|fid| self.heap.functions.get(fid.0).super_is_null) {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "Super constructor is not a constructor".into()
                            ))
                        );
                    }
                    let super_ctor = owner_fid.and_then(|fid| {
                        let backing = self.heap.functions.get(fid.0).backing_object?;
                        let s = self.heap.objects.get(backing.0).shape;
                        let super_back = self.heap.shapes.get(s).prototype?;
                        self.find_fn_by_backing(super_back)
                    });
                    if let Some(sc) = super_ctor {
                        let super_is_native_ctor = sc
                            .as_native_fn()
                            .and_then(|id| self.heap.native_fn(id))
                            .is_some_and(|entry| entry.is_constructor);
                        match try_vm!(
                            realm,
                            self.invoke_dispatch(
                                realm,
                                reg_base + a,
                                sc,
                                this_val,
                                args,
                                super_is_native_ctor,
                                caller_new_target
                            )
                        ) {
                            Some(ret) => {
                                if super_already_initialized {
                                    try_vm!(
                                        realm,
                                        Err(VmError::ReferenceError(
                                            "Super constructor may only be called once".into()
                                        ))
                                    );
                                }
                                if let Some(ret_obj) = ret.as_object() {
                                    if let Some(derived_proto) = try_vm!(
                                        realm,
                                        self.get_ctor_prototype(realm, caller_new_target)
                                    ) {
                                        self.heap
                                            .set_object_prototype(ret_obj, Some(derived_proto));
                                    }
                                    self.set_frame_this(frame_idx, ret);
                                    let cell = self.frames[frame_idx].super_init_cell;
                                    self.set_super_initialized(cell);
                                } else if let Some(arr_id) = ret.as_array() {
                                    if let Some(derived_proto) = try_vm!(
                                        realm,
                                        self.get_ctor_prototype(realm, caller_new_target)
                                    ) {
                                        self.set_array_prototype(arr_id, Some(derived_proto));
                                    }
                                    self.set_frame_this(frame_idx, ret);
                                    let cell = self.frames[frame_idx].super_init_cell;
                                    self.set_super_initialized(cell);
                                } else if ret.is_function() {
                                    self.set_frame_this(frame_idx, ret);
                                    let cell = self.frames[frame_idx].super_init_cell;
                                    self.set_super_initialized(cell);
                                }
                                self.regs[reg_base + a] = self.frame_this_value(frame_idx);
                            }
                            None => {
                                let last = self.frames.len() - 1;
                                self.frames[last].is_super_construct = true;
                                self.frames[last].new_target = caller_new_target;
                                self.frames[last].super_bind_throws = super_already_initialized;
                            }
                        }
                    } else {
                        self.regs[reg_base + a] = this_val;
                    }
                }
                OpCode::Await => {
                    let awaited = self.regs[reg_base + inst.b() as usize];
                    let active_gen = self.frames[frame_idx].active_generator;
                    if active_gen.is_none() && self.frames[frame_idx].async_promise.is_none() {
                        try_vm!(
                            realm,
                            Err(VmError::SyntaxError("await outside async function".into()))
                        );
                    }
                    if let Some(gen_id) = active_gen {
                        if !self.generator_is_async(gen_id) {
                            try_vm!(
                                realm,
                                Err(VmError::SyntaxError("await outside async function".into()))
                            );
                        }
                    }
                    let target_p = promise_resolve_value(self, realm, awaited)?;
                    let target_root = self.push_root(JsValue::from_object(target_p));
                    let (is_top_call, ret_reg, async_p) = try_vm!(
                        realm,
                        self.suspend_awaiting_promise(
                            frame_idx,
                            a as u8,
                            target_p,
                            active_gen,
                            SuspendedAsyncKind::Await
                        )
                    );
                    self.pop_roots(target_root);

                    if is_top_call || self.frames.len() <= base_depth {
                        return Ok(async_p
                            .map(JsValue::from_object)
                            .unwrap_or(JsValue::UNDEFINED));
                    }
                    if let Some(async_p) = async_p {
                        self.regs[ret_reg] = JsValue::from_object(async_p);
                    } else {
                        return Ok(JsValue::UNDEFINED);
                    }
                }
                OpCode::Jump => {
                    let offset = inst.sbx() as isize;
                    if offset < 0 {
                        self.tick_fuel()?;
                    }
                    let next_pc = (self.frames[frame_idx].pc as isize + offset) as usize;
                    self.frames[frame_idx].pc = next_pc;
                }
                OpCode::JumpIfFalse => {
                    let cond = self.regs[reg_base + a];
                    if !self.is_truthy(cond) {
                        let offset = inst.sbx() as isize;
                        if offset < 0 {
                            self.tick_fuel()?;
                        }
                        self.frames[frame_idx].pc =
                            (self.frames[frame_idx].pc as isize + offset) as usize;
                    }
                }
                OpCode::JumpIfTrue => {
                    let cond = self.regs[reg_base + a];
                    if self.is_truthy(cond) {
                        let offset = inst.sbx() as isize;
                        if offset < 0 {
                            self.tick_fuel()?;
                        }
                        self.frames[frame_idx].pc =
                            (self.frames[frame_idx].pc as isize + offset) as usize;
                    }
                }
                OpCode::JumpIfNullish => {
                    let cond = self.regs[reg_base + a];
                    if cond.is_nullish() {
                        let offset = inst.sbx() as isize;
                        if offset < 0 {
                            self.tick_fuel()?;
                        }
                        self.frames[frame_idx].pc =
                            (self.frames[frame_idx].pc as isize + offset) as usize;
                    }
                }
                OpCode::JumpIfNotNullish => {
                    let cond = self.regs[reg_base + a];
                    if !cond.is_nullish() {
                        let offset = inst.sbx() as isize;
                        if offset < 0 {
                            self.tick_fuel()?;
                        }
                        self.frames[frame_idx].pc =
                            (self.frames[frame_idx].pc as isize + offset) as usize;
                    }
                }
                OpCode::JumpIfNotUndef => {
                    let cond = self.regs[reg_base + a];
                    if !cond.is_undefined() {
                        let offset = inst.sbx() as isize;
                        if offset < 0 {
                            self.tick_fuel()?;
                        }
                        self.frames[frame_idx].pc =
                            (self.frames[frame_idx].pc as isize + offset) as usize;
                    }
                }
                OpCode::Throw => {
                    let exc = self.regs[reg_base + a];
                    self.handle_exception(base_depth, realm, VmError::Throw(exc))?;
                    if self.frames.len() <= base_depth {
                        return Ok(JsValue::UNDEFINED);
                    }
                }
                OpCode::Call | OpCode::CallMethod | OpCode::CallEval | OpCode::CallEvalMethod => {
                    self.tick_fuel()?;
                    let direct_eval_op = matches!(op, OpCode::CallEval | OpCode::CallEvalMethod);
                    let eval_site = if direct_eval_op {
                        let extra = self.heap.protos[proto_id as usize].code[pc + 1];
                        self.frames[frame_idx].pc = pc + 2;
                        Some(extra.prop_const_idx() as usize)
                    } else {
                        None
                    };
                    let callee_reg = reg_base + inst.b() as usize;
                    let argc = inst.c() as usize;
                    let callee = self.regs[callee_reg];
                    let this_val = if matches!(op, OpCode::CallMethod | OpCode::CallEvalMethod) {
                        self.regs[callee_reg - 1]
                    } else {
                        JsValue::UNDEFINED
                    };
                    let args = self.regs[callee_reg + 1..callee_reg + 1 + argc].to_vec();
                    if let Some(site_idx) = eval_site.filter(|_| self.is_intrinsic_eval(callee)) {
                        let ret =
                            try_vm!(realm, self.direct_eval(realm, frame_idx, site_idx, &args));
                        self.regs[reg_base + a] = ret;
                    } else if let Some(ret) = try_vm!(
                        realm,
                        self.invoke_dispatch(
                            realm,
                            reg_base + a,
                            callee,
                            this_val,
                            args,
                            false,
                            JsValue::UNDEFINED,
                        )
                    ) {
                        self.regs[reg_base + a] = ret;
                    }
                }
                OpCode::Construct => {
                    self.tick_fuel()?;
                    try_vm!(realm, self.gc_safepoint());
                    let callee_reg = reg_base + inst.b() as usize;
                    let argc = inst.c() as usize;
                    let callee = self.regs[callee_reg];
                    let args = self.regs[callee_reg + 1..callee_reg + 1 + argc].to_vec();
                    if let Some(ret) = try_vm!(
                        realm,
                        self.invoke_dispatch(
                            realm,
                            reg_base + a,
                            callee,
                            JsValue::UNDEFINED,
                            args,
                            true,
                            callee,
                        )
                    ) {
                        self.regs[reg_base + a] = ret;
                    }
                }
                OpCode::CallSpread
                | OpCode::CallMethodSpread
                | OpCode::ConstructSpread
                | OpCode::CallEvalSpread
                | OpCode::CallEvalMethodSpread => {
                    self.tick_fuel()?;
                    let direct_eval_op =
                        matches!(op, OpCode::CallEvalSpread | OpCode::CallEvalMethodSpread);
                    let eval_site = if direct_eval_op {
                        let extra = self.heap.protos[proto_id as usize].code[pc + 1];
                        self.frames[frame_idx].pc = pc + 2;
                        Some(extra.prop_const_idx() as usize)
                    } else {
                        None
                    };
                    let callee_reg = reg_base + inst.b() as usize;
                    let arr_reg = reg_base + inst.c() as usize;
                    let callee = self.regs[callee_reg];
                    let args = self.regs[arr_reg]
                        .as_array()
                        .map(|aid| self.heap.arrays.get(aid.0).elements.clone())
                        .unwrap_or_default();
                    let this_val =
                        if matches!(op, OpCode::CallMethodSpread | OpCode::CallEvalMethodSpread) {
                            self.regs[callee_reg - 1]
                        } else {
                            JsValue::UNDEFINED
                        };
                    let is_ctor = op == OpCode::ConstructSpread;
                    if let Some(site_idx) = eval_site.filter(|_| self.is_intrinsic_eval(callee)) {
                        let ret =
                            try_vm!(realm, self.direct_eval(realm, frame_idx, site_idx, &args));
                        self.regs[reg_base + a] = ret;
                    } else if let Some(ret) = try_vm!(
                        realm,
                        self.invoke_dispatch(
                            realm,
                            reg_base + a,
                            callee,
                            this_val,
                            args,
                            is_ctor,
                            callee,
                        )
                    ) {
                        self.regs[reg_base + a] = ret;
                    }
                }
                OpCode::Return => {
                    let mut ret_val = self.regs[reg_base + a];
                    self.close_upvalues_from(reg_base);
                    let popped_this = self.frame_this_value(frame_idx);
                    let popped = self.frames.pop().unwrap();
                    self.regs.truncate(popped.reg_base);
                    if let Some(gen_id) = popped.active_generator {
                        if self.generator_is_async(gen_id) {
                            self.complete_async_generator_with_value(gen_id, ret_val)?;
                        } else {
                            set_generator_completed(self, gen_id);
                        }
                    }
                    if let Some(p) = popped.async_promise {
                        if let Some(ns) = popped.module_ns {
                            fulfill_promise(self, p, JsValue::from_object(ns));
                        } else {
                            resolve_promise(self, p, ret_val)?;
                        }
                        ret_val = JsValue::from_object(p);
                    } else if popped.is_construct || popped.is_super_construct {
                        let is_derived = popped.super_init_cell.is_some();
                        if Self::is_object_like(ret_val) {
                            // Returning an object is always allowed.
                        } else if is_derived {
                            if !ret_val.is_undefined() {
                                self.handle_exception(
                                    base_depth,
                                    popped.realm,
                                    VmError::TypeError(
                                        "Derived constructors may only return object or undefined"
                                            .into(),
                                    ),
                                )?;
                                if self.frames.len() <= base_depth {
                                    return Ok(JsValue::UNDEFINED);
                                }
                                continue;
                            }
                            if popped_this.is_tdz() {
                                self.handle_exception(
                                    base_depth,
                                    popped.realm,
                                    VmError::ReferenceError(
                                        "Must call super constructor in derived class before accessing 'this' or returning from derived constructor"
                                            .into(),
                                    ),
                                )?;
                                if self.frames.len() <= base_depth {
                                    return Ok(JsValue::UNDEFINED);
                                }
                                continue;
                            }
                            ret_val = popped_this;
                        } else {
                            ret_val = popped_this;
                        }
                    }
                    if popped.is_top || self.frames.len() <= base_depth {
                        return Ok(ret_val);
                    }
                    if popped.is_super_construct {
                        if popped.super_bind_throws {
                            let caller_idx = self.frames.len() - 1;
                            let caller_realm = self.frames[caller_idx].realm;
                            self.handle_exception(
                                base_depth,
                                caller_realm,
                                VmError::ReferenceError(
                                    "Super constructor may only be called once".into(),
                                ),
                            )?;
                            if self.frames.len() <= base_depth {
                                return Ok(JsValue::UNDEFINED);
                            }
                            continue;
                        }
                        let caller_idx = self.frames.len() - 1;
                        self.set_frame_this(caller_idx, ret_val);
                        let cell = self.frames[caller_idx].super_init_cell;
                        self.set_super_initialized(cell);
                    }
                    self.regs[popped.ret_reg] = ret_val;
                }
                OpCode::LoadArguments => {
                    try_vm!(realm, self.gc_safepoint());
                    let raw = self
                        .frames
                        .iter()
                        .rev()
                        .find(|f| !self.heap.protos[f.proto_id as usize].is_arrow)
                        .map(|f| f.raw_args.clone())
                        .unwrap_or_default();
                    let arr = self.heap.alloc_array(raw);
                    self.regs[reg_base + a] = JsValue::from_array(arr);
                }
                OpCode::Yield | OpCode::YieldStar => {
                    let yielded = self.regs[reg_base + inst.b() as usize];
                    let mode_reg = if op == OpCode::YieldStar {
                        Some(inst.c() as usize)
                    } else {
                        None
                    };
                    let gen_opt = self.frames[frame_idx].active_generator;
                    let gen_id = try_vm!(
                        realm,
                        gen_opt.ok_or_else(|| {
                            VmError::SyntaxError("yield outside generator function".into())
                        })
                    );
                    if self.generator_is_async(gen_id) {
                        if op == OpCode::YieldStar {
                            let suspended_upvalues = self.suspend_upvalues_from(reg_base);
                            let this_val = self.frame_this_value(frame_idx);
                            let popped = self.frames.pop().unwrap();
                            let saved_regs = self.regs
                                [popped.reg_base..popped.reg_base + popped.max_regs]
                                .to_vec();
                            self.regs.truncate(popped.reg_base);
                            for &v in &saved_regs {
                                self.heap.write_barrier(v);
                            }
                            let ex = self.heap.objects.get(gen_id.0).exotic;
                            let (gen_realm, request) = {
                                let ExoticData::Generator(gen) = self.heap.exotics.get_mut(ex)
                                else {
                                    return Err(VmError::TypeError(
                                        "not an AsyncGenerator object".into(),
                                    ));
                                };
                                gen.status = GeneratorStatus::SuspendedYield;
                                gen.pc = popped.pc;
                                gen.resume_reg = a;
                                gen.resume_mode_reg = mode_reg;
                                gen.regs = saved_regs;
                                gen.this_val = this_val;
                                gen.upvalues = popped.upvalues;
                                gen.raw_args = popped.raw_args;
                                gen.suspended_upvalues = suspended_upvalues;
                                (gen.realm, gen.current_request.take())
                            };
                            if let Some(promise) = request {
                                let promise_root = self.push_root(JsValue::from_object(promise));
                                let iter_result = make_iter_result(self, gen_realm, yielded, false);
                                let result_root = self.push_root(iter_result);
                                let outcome = resolve_promise(self, promise, iter_result);
                                self.pop_roots(result_root);
                                self.pop_roots(promise_root);
                                outcome?;
                            }
                            if popped.is_top || self.frames.len() <= base_depth {
                                return Ok(JsValue::UNDEFINED);
                            }
                            self.regs[popped.ret_reg] = JsValue::UNDEFINED;
                        } else {
                            let target_p =
                                try_vm!(realm, promise_resolve_value(self, realm, yielded));
                            let target_root = self.push_root(JsValue::from_object(target_p));
                            self.push_root(JsValue::from_object(gen_id));
                            let suspended_upvalues = self.suspend_upvalues_from(reg_base);
                            let this_val = self.frame_this_value(frame_idx);
                            let popped = self.frames.pop().unwrap();
                            let saved_regs = self.regs
                                [popped.reg_base..popped.reg_base + popped.max_regs]
                                .to_vec();
                            self.regs.truncate(popped.reg_base);
                            let frame_id = self.heap.alloc_async_frame(SuspendedAsyncFrame {
                                proto_id: popped.proto_id,
                                func_val: popped.func_val,
                                realm: popped.realm,
                                pc: popped.pc,
                                resume_reg: a,
                                resume_mode_reg: mode_reg,
                                regs: saved_regs,
                                this_val,
                                new_target: popped.new_target,
                                this_cell: popped.this_cell,
                                super_init_cell: popped.super_init_cell,
                                this_placeholder_cell: popped.this_placeholder_cell,
                                upvalues: popped.upvalues,
                                raw_args: popped.raw_args,
                                promise: None,
                                module_ns: popped.module_ns,
                                generator_id: Some(gen_id),
                                kind: SuspendedAsyncKind::Yield,
                                suspended_upvalues,
                            });
                            attach_reaction(
                                self,
                                target_p,
                                PromiseReaction::ResumeAsync { frame_id },
                            );
                            self.pop_roots(target_root);
                            if popped.is_top || self.frames.len() <= base_depth {
                                return Ok(JsValue::UNDEFINED);
                            }
                            self.regs[popped.ret_reg] = JsValue::UNDEFINED;
                        }
                    } else {
                        let suspended_upvalues = self.suspend_upvalues_from(reg_base);
                        let this_val = self.frame_this_value(frame_idx);
                        let popped = self.frames.pop().unwrap();
                        let saved_regs =
                            self.regs[popped.reg_base..popped.reg_base + popped.max_regs].to_vec();
                        self.regs.truncate(popped.reg_base);
                        let ex = self.heap.objects.get(gen_id.0).exotic;
                        if let ExoticData::Generator(gen) = self.heap.exotics.get_mut(ex) {
                            gen.status = GeneratorStatus::SuspendedYield;
                            gen.pc = popped.pc;
                            gen.resume_reg = a;
                            gen.resume_mode_reg = mode_reg;
                            gen.regs = saved_regs;
                            gen.this_val = this_val;
                            gen.upvalues = popped.upvalues;
                            gen.raw_args = popped.raw_args;
                            gen.suspended_upvalues = suspended_upvalues;
                        }
                        if popped.is_top || self.frames.len() <= base_depth {
                            return Ok(yielded);
                        }
                        self.regs[popped.ret_reg] = yielded;
                    }
                }
                OpCode::SuspendGeneratorStart => {
                    let frame = &self.frames[frame_idx];
                    let proto_id = frame.proto_id;
                    let func_val = frame.func_val;
                    let realm = frame.realm;
                    let pc = frame.pc;
                    let reg_base = frame.reg_base;
                    let max_regs = frame.max_regs;
                    let this_val = frame.this_val;
                    let upvalues = frame.upvalues.clone();
                    let raw_args = frame.raw_args.clone();
                    let saved_regs = self.regs[reg_base..reg_base + max_regs].to_vec();
                    let (gen_proto, gen_is_async) = {
                        let r = &self.realms[realm.0 as usize];
                        if self.heap.protos[proto_id as usize].is_async {
                            (r.async_generator_proto, true)
                        } else {
                            (r.generator_proto, false)
                        }
                    };
                    let gen_obj = self.heap.alloc_object_with_exotic(
                        Some(gen_proto),
                        ExoticData::Generator(Box::new(GeneratorState {
                            status: GeneratorStatus::SuspendedStart,
                            proto_id,
                            func_val,
                            realm,
                            is_async: gen_is_async,
                            pc,
                            resume_reg: 0,
                            resume_mode_reg: None,
                            regs: saved_regs,
                            this_val,
                            upvalues,
                            raw_args,
                            requests: std::collections::VecDeque::new(),
                            current_request: None,
                            suspended_upvalues: Vec::new(),
                        })),
                    );
                    self.close_upvalues_from(reg_base);
                    let popped = self.frames.pop().unwrap();
                    self.regs.truncate(popped.reg_base);
                    return Ok(JsValue::from_object(gen_obj));
                }
                OpCode::ThrowTypeError => {
                    try_vm!(
                        realm,
                        Err(VmError::TypeError(
                            "iterator does not have a throw method".into()
                        ))
                    );
                }
                OpCode::ImportAsync => {
                    try_vm!(realm, self.gc_safepoint());
                    let spec_val = self.regs[reg_base + inst.b() as usize];
                    let promise_obj = alloc_promise(self, realm);
                    let p_val = JsValue::from_object(promise_obj);
                    let promise_root = self.push_root(p_val);
                    let referrer = self
                        .module_stack
                        .last()
                        .map(|(id, _, _)| id.clone())
                        .unwrap_or_default();
                    let referrer_units: Vec<u16> = referrer.encode_utf16().collect();
                    let outcome = (|| -> Result<(), VmError> {
                        let spec_units = match self.value_to_js_string_units(realm, spec_val) {
                            Ok(units) => units,
                            Err(e) => {
                                let reason = self.vm_error_to_thrown(realm, e)?;
                                let reason_root = self.push_root(reason);
                                reject_promise(self, promise_obj, reason);
                                self.pop_roots(reason_root);
                                return Ok(());
                            }
                        };
                        let resolution = match self.prepare_module(
                            realm,
                            &referrer_units,
                            &spec_units,
                            None,
                            false,
                        ) {
                            Ok(r) => r,
                            Err(e) => {
                                let reason = self.vm_error_to_thrown(realm, e)?;
                                let reason_root = self.push_root(reason);
                                reject_promise(self, promise_obj, reason);
                                self.pop_roots(reason_root);
                                return Ok(());
                            }
                        };
                        let ns_obj = match resolution {
                            ModuleResolution::Cached(ns) => ns,
                            ModuleResolution::Fresh(prepared) => {
                                match self.run_prepared_module(realm, prepared) {
                                    Ok(ns) => ns,
                                    Err(e) => {
                                        let reason = self.vm_error_to_thrown(realm, e)?;
                                        let reason_root = self.push_root(reason);
                                        reject_promise(self, promise_obj, reason);
                                        self.pop_roots(reason_root);
                                        return Ok(());
                                    }
                                }
                            }
                        };
                        match self.module_eval_promise_state(realm, ns_obj) {
                            Some((promise, PromiseState::Pending)) => {
                                let fulfill_fn = self.heap.register_native_kind(
                                    AtomId::EMPTY,
                                    NativeKind::ModuleImportFulfill {
                                        promise: promise_obj,
                                    },
                                );
                                attach_reaction(
                                    self,
                                    promise,
                                    PromiseReaction::Callback {
                                        on_fulfill: JsValue::from_native_fn(fulfill_fn),
                                        on_reject: JsValue::UNDEFINED,
                                        target: Some(promise_obj),
                                        cap_resolve: JsValue::UNDEFINED,
                                        cap_reject: JsValue::UNDEFINED,
                                    },
                                );
                            }
                            Some((_, PromiseState::Fulfilled(value))) => {
                                fulfill_promise(self, promise_obj, value);
                            }
                            Some((_, PromiseState::Rejected(reason))) => {
                                reject_promise(self, promise_obj, reason);
                            }
                            None => {
                                fulfill_promise(self, promise_obj, JsValue::from_object(ns_obj));
                            }
                        }
                        Ok(())
                    })();
                    self.pop_roots(promise_root);
                    outcome?;
                    self.regs[reg_base + a] = p_val;
                }
                OpCode::InitTemplateObject => {
                    let tpl_val = self.regs[reg_base + a];
                    let raw_val = self.regs[reg_base + inst.b() as usize];
                    if let (Some(tpl_id), Some(raw_id)) = (tpl_val.as_array(), raw_val.as_array()) {
                        self.heap.arrays.get_mut(raw_id.0).frozen = true;
                        let backing = self.heap.ensure_array_backing_object(tpl_id);
                        let raw_atom = self.atoms.intern("raw");
                        self.heap.set_own_property_with_flags(
                            backing,
                            raw_atom.into(),
                            raw_val,
                            PropertyFlags::NON_ENUM_CONST,
                        );
                        self.heap.freeze_object(backing);
                        self.heap.arrays.get_mut(tpl_id.0).frozen = true;
                    }
                }
                OpCode::NewRegExp => {
                    let extra = self.heap.protos[proto_id as usize].code[pc + 1];
                    self.frames[frame_idx].pc = pc + 2;
                    try_vm!(realm, self.gc_safepoint());
                    let pat_atom =
                        match self.heap.protos[proto_id as usize].constants[inst.bx() as usize] {
                            Constant::Atom(at) => at,
                            _ => unreachable!("NewRegExp pattern expects atom constant"),
                        };
                    let flg_atom =
                        match self.heap.protos[proto_id as usize].constants[extra.0 as usize] {
                            Constant::Atom(at) => at,
                            _ => unreachable!("NewRegExp flags expects atom constant"),
                        };
                    let pat_units = self.atom_utf16_units(pat_atom);
                    let pat = crate::regexp::escape_lone_surrogates(&pat_units);
                    let flg = self.atoms.get(flg_atom).to_string();
                    let obj = try_vm!(
                        realm,
                        crate::builtins::regexp::alloc_regexp(self, realm, &pat, &flg)
                    );
                    self.regs[reg_base + a] = JsValue::from_object(obj);
                }
                OpCode::ImportModule => {
                    let Constant::Atom(spec_atom) =
                        self.heap.protos[proto_id as usize].constants[inst.bx() as usize]
                    else {
                        unreachable!("ImportModule expects atom constant");
                    };
                    let spec_units = self.atom_utf16_units(spec_atom);
                    let referrer = self
                        .module_stack
                        .last()
                        .map(|(id, _, _)| id.clone())
                        .unwrap_or_default();
                    let referrer_units: Vec<u16> = referrer.encode_utf16().collect();
                    let current_ns = self.module_stack.last().map(|(_, ns, _)| *ns);
                    let resolution = try_vm!(
                        realm,
                        self.prepare_module(realm, &referrer_units, &spec_units, None, false)
                    );
                    let dep_ns = match &resolution {
                        ModuleResolution::Cached(ns) => *ns,
                        ModuleResolution::Fresh(prepared) => prepared.namespace,
                    };
                    if let Some(cur_ns) = current_ns {
                        if let Some(record) = self
                            .realms
                            .get_mut(realm.0 as usize)
                            .and_then(|rd| rd.module_records.get_mut(&cur_ns))
                        {
                            record.imports_by_spec.insert(spec_atom, dep_ns);
                        }
                        self.heap.write_barrier(JsValue::from_object(dep_ns));
                    }
                    let dep_ns = match resolution {
                        ModuleResolution::Cached(ns) => ns,
                        ModuleResolution::Fresh(prepared) => {
                            try_vm!(realm, self.run_prepared_module(realm, prepared))
                        }
                    };
                    self.regs[reg_base + a] = JsValue::from_object(dep_ns);
                    let is_ancestor = self.module_stack.iter().any(|(_, ns, _)| *ns == dep_ns);
                    if !is_ancestor {
                        match self.module_eval_promise_state(realm, dep_ns) {
                            Some((promise, PromiseState::Pending)) => {
                                let (is_top_call, ret_reg, async_p) = try_vm!(
                                    realm,
                                    self.suspend_awaiting_promise(
                                        frame_idx,
                                        a as u8,
                                        promise,
                                        None,
                                        SuspendedAsyncKind::Await
                                    )
                                );
                                let Some(async_p) = async_p else {
                                    return Ok(JsValue::UNDEFINED);
                                };
                                if is_top_call || self.frames.len() <= base_depth {
                                    return Ok(JsValue::from_object(async_p));
                                }
                                self.regs[ret_reg] = JsValue::from_object(async_p);
                            }
                            Some((_, PromiseState::Rejected(reason))) => {
                                try_vm!(realm, Err(VmError::Throw(reason)));
                            }
                            _ => {}
                        }
                    }
                }
                OpCode::ExportBinding => {
                    let Constant::Atom(export_atom) =
                        self.heap.protos[proto_id as usize].constants[inst.bx() as usize]
                    else {
                        unreachable!("ExportBinding expects atom constant");
                    };
                    let cell_val = self.regs[reg_base + a];
                    let Some(cell) = cell_val.as_object() else {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError(
                                "export binding must reference a cell".into()
                            ))
                        );
                        continue;
                    };
                    if let Some(&(_, exports_obj, _)) = self.module_stack.last() {
                        if let Some(record) = self
                            .realms
                            .get_mut(realm.0 as usize)
                            .and_then(|rd| rd.module_records.get_mut(&exports_obj))
                        {
                            record
                                .exports
                                .insert(export_atom, ModuleExportEntry::Local { cell });
                        }
                        self.heap.write_barrier(JsValue::from_object(cell));
                    } else {
                        try_vm!(
                            realm,
                            Err(VmError::SyntaxError(
                                "export statement outside module".into()
                            ))
                        );
                    }
                }
                OpCode::NewCell => {
                    try_vm!(realm, self.gc_safepoint());
                    let initial = if inst.bx() != 0 {
                        JsValue::TDZ
                    } else {
                        JsValue::UNDEFINED
                    };
                    let cell = self.new_binding_cell(initial);
                    self.regs[reg_base + a] = JsValue::from_object(cell);
                }
                OpCode::GetCell => {
                    let cell_val = self.regs[reg_base + inst.b() as usize];
                    let Some(cell) = cell_val.as_object() else {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError("invalid module binding cell".into()))
                        );
                        continue;
                    };
                    let val = self.binding_cell_get(cell);
                    if val.is_tdz() {
                        try_vm!(
                            realm,
                            Err(VmError::ReferenceError(
                                "cannot access lexical variable before initialization".into()
                            ))
                        );
                        continue;
                    }
                    self.regs[reg_base + a] = val;
                }
                OpCode::SetCell | OpCode::InitCell => {
                    let cell_val = self.regs[reg_base + a];
                    let src = self.regs[reg_base + inst.b() as usize];
                    let Some(cell) = cell_val.as_object() else {
                        try_vm!(
                            realm,
                            Err(VmError::TypeError("invalid module binding cell".into()))
                        );
                        continue;
                    };
                    if op == OpCode::SetCell && self.binding_cell_get(cell).is_tdz() {
                        try_vm!(
                            realm,
                            Err(VmError::ReferenceError(
                                "cannot assign lexical variable before initialization".into()
                            ))
                        );
                        continue;
                    }
                    self.binding_cell_set(realm, cell, src);
                }
                OpCode::ImportBinding => {
                    let extra = self.heap.protos[proto_id as usize].code[pc + 1];
                    self.frames[frame_idx].pc = pc + 2;
                    let Constant::Atom(imported_atom) = self.heap.protos[proto_id as usize]
                        .constants[extra.prop_const_idx() as usize]
                    else {
                        unreachable!("ImportBinding expects atom constant");
                    };
                    let ns_val = self.regs[reg_base + inst.b() as usize];
                    let Some(ns_obj) = ns_val.as_object() else {
                        try_vm!(
                            realm,
                            Err(VmError::SyntaxError(
                                "import target is not a module namespace".into()
                            ))
                        );
                        continue;
                    };
                    let cell =
                        try_vm!(realm, self.module_import_cell(realm, ns_obj, imported_atom));
                    self.regs[reg_base + a] = JsValue::from_object(cell);
                }
                OpCode::RegisterReExport => {
                    let extra = self.heap.protos[proto_id as usize].code[pc + 1];
                    self.frames[frame_idx].pc = pc + 2;
                    let Constant::Atom(exported_atom) =
                        self.heap.protos[proto_id as usize].constants[inst.bx() as usize]
                    else {
                        unreachable!("RegisterReExport expects atom constant");
                    };
                    let Constant::Atom(specifier_atom) = self.heap.protos[proto_id as usize]
                        .constants[extra.prop_const_idx() as usize]
                    else {
                        unreachable!("RegisterReExport expects specifier atom constant");
                    };
                    let Constant::Atom(imported_atom) = self.heap.protos[proto_id as usize]
                        .constants[extra.prop_ic_slot() as usize]
                    else {
                        unreachable!("RegisterReExport expects imported atom constant");
                    };
                    if let Some(&(_, module_ns, _)) = self.module_stack.last() {
                        if let Some(record) = self
                            .realms
                            .get_mut(realm.0 as usize)
                            .and_then(|rd| rd.module_records.get_mut(&module_ns))
                        {
                            record.exports.insert(
                                exported_atom,
                                ModuleExportEntry::Specifier {
                                    specifier: specifier_atom,
                                    name: imported_atom,
                                },
                            );
                        }
                    } else {
                        try_vm!(
                            realm,
                            Err(VmError::SyntaxError(
                                "export statement outside module".into()
                            ))
                        );
                        continue;
                    }
                }
                OpCode::RegisterStarExport => {
                    let Constant::Atom(spec_atom) =
                        self.heap.protos[proto_id as usize].constants[inst.bx() as usize]
                    else {
                        unreachable!("RegisterStarExport expects atom constant");
                    };
                    if let Some(&(_, module_ns, _)) = self.module_stack.last() {
                        if let Some(record) = self
                            .realms
                            .get_mut(realm.0 as usize)
                            .and_then(|rd| rd.module_records.get_mut(&module_ns))
                        {
                            if !record.star_specifiers.contains(&spec_atom) {
                                record.star_specifiers.push(spec_atom);
                            }
                        }
                    } else {
                        try_vm!(
                            realm,
                            Err(VmError::SyntaxError(
                                "export statement outside module".into()
                            ))
                        );
                        continue;
                    }
                }
                OpCode::FinalizeModule => {
                    let partial = inst.bx() != 0;
                    try_vm!(realm, self.finalize_current_module(realm, partial));
                }
            }
        }
    }

    pub(crate) fn ensure_define_target(
        &mut self,
        realm: RealmId,
        val: JsValue,
    ) -> Option<ObjectId> {
        if let Some(obj_id) = val.as_object() {
            Some(obj_id)
        } else if let Some(fn_id) = val.as_function() {
            let obj_proto = self.realms[realm.0 as usize].object_proto;
            Some(self.heap.ensure_fn_backing_object(fn_id, obj_proto))
        } else if let Some(nf_id) = val.as_native_fn() {
            self.heap.native_fn(nf_id)?;
            let obj_proto = self.realms[realm.0 as usize].object_proto;
            Some(self.heap.ensure_native_backing_object(nf_id, obj_proto))
        } else {
            None
        }
    }

    pub(crate) fn find_fn_by_backing(&self, backing: ObjectId) -> Option<JsValue> {
        for fid in self.heap.functions.iter_live_ids() {
            if self.heap.functions.get(fid).backing_object == Some(backing) {
                return Some(JsValue::from_function(crate::arena::FunctionId(fid)));
            }
        }
        for id in self.heap.native_fns.iter_live_ids() {
            if self
                .heap
                .native_fns
                .get_live(id as usize)
                .map(|nf| nf.backing_object)
                == Some(Some(backing))
            {
                return Some(JsValue::from_native_fn(NativeFnId(id)));
            }
        }
        None
    }

    pub(crate) fn is_object_like(value: JsValue) -> bool {
        value.is_object()
            || value.is_array()
            || value.is_function()
            || value.is_native_fn()
            || value.is_host_object()
    }

    pub(crate) fn set_function_property(
        &mut self,
        realm: RealmId,
        fn_id: FunctionId,
        key: PropKey,
        val: JsValue,
        strict: bool,
    ) -> Result<(), VmError> {
        if key == PropKey::Atom(AtomId::PROTOTYPE) && self.function_has_own_prototype(fn_id) {
            if !self.heap.functions.get(fn_id.0).prototype_writable {
                if strict {
                    return Err(VmError::TypeError(
                        "Cannot assign to read only property".into(),
                    ));
                }
                return Ok(());
            }
            if let Some(p_obj) = val.as_object() {
                self.heap.write_barrier(JsValue::from_object(p_obj));
                self.heap.functions.get_mut(fn_id.0).prototype_prop = Some(p_obj);
            }
            return Ok(());
        }
        let obj_proto = self.realms[realm.0 as usize].object_proto;
        let backing = self.heap.ensure_fn_backing_object(fn_id, obj_proto);
        if matches!(key, PropKey::Atom(AtomId::NAME | AtomId::LENGTH))
            && self.heap.lookup_own_property_entry(backing, key).is_none()
        {
            let func = self.heap.functions.get(fn_id.0);
            let deleted = if key == PropKey::Atom(AtomId::NAME) {
                func.name_deleted
            } else {
                func.length_deleted
            };
            if !deleted {
                if strict {
                    return Err(VmError::TypeError(
                        "Cannot assign to read only property".into(),
                    ));
                }
                return Ok(());
            }
        }
        let _ = self.ordinary_set_property(
            realm,
            backing,
            JsValue::from_function(fn_id),
            key,
            val,
            strict,
        )?;
        Ok(())
    }

    pub(crate) fn delete_function_property(&mut self, fn_id: FunctionId, key: PropKey) -> bool {
        if key == PropKey::Atom(AtomId::PROTOTYPE) && self.function_has_own_prototype(fn_id) {
            return false;
        }
        if let Some(backing) = self.heap.functions.get(fn_id.0).backing_object {
            if self.heap.lookup_own_property_entry(backing, key).is_some()
                && !self.heap.delete_own_property(backing, key)
            {
                return false;
            }
        }
        match key {
            PropKey::Atom(AtomId::NAME) => {
                self.heap.functions.get_mut(fn_id.0).name_deleted = true;
            }
            PropKey::Atom(AtomId::LENGTH) => {
                self.heap.functions.get_mut(fn_id.0).length_deleted = true;
            }
            _ => {}
        }
        true
    }

    pub(crate) fn set_native_function_property(
        &mut self,
        realm: RealmId,
        nf_id: NativeFnId,
        key: PropKey,
        val: JsValue,
        strict: bool,
    ) -> Result<(), VmError> {
        let obj_proto = self.realms[realm.0 as usize].object_proto;
        let backing = self.heap.ensure_native_backing_object(nf_id, obj_proto);
        if matches!(key, PropKey::Atom(AtomId::NAME | AtomId::LENGTH))
            && self.heap.lookup_own_property_entry(backing, key).is_none()
        {
            let entry = self
                .heap
                .native_fn(nf_id)
                .expect("native function entry disappeared");
            let deleted = if key == PropKey::Atom(AtomId::NAME) {
                entry.name_deleted
            } else {
                entry.length_deleted
            };
            if !deleted {
                if strict {
                    return Err(VmError::TypeError(
                        "Cannot assign to read only property".into(),
                    ));
                }
                return Ok(());
            }
        }
        let _ = self.ordinary_set_property(
            realm,
            backing,
            JsValue::from_native_fn(nf_id),
            key,
            val,
            strict,
        )?;
        Ok(())
    }

    pub(crate) fn delete_native_function_property(
        &mut self,
        nf_id: NativeFnId,
        key: PropKey,
    ) -> bool {
        if let Some(backing) = self.heap.native_fn(nf_id).and_then(|e| e.backing_object) {
            if self.heap.lookup_own_property_entry(backing, key).is_some()
                && !self.heap.delete_own_property(backing, key)
            {
                return false;
            }
        }
        match key {
            PropKey::Atom(AtomId::NAME) => {
                if let Some(entry) = self.heap.native_fn_mut(nf_id) {
                    entry.name_deleted = true;
                }
            }
            PropKey::Atom(AtomId::LENGTH) => {
                if let Some(entry) = self.heap.native_fn_mut(nf_id) {
                    entry.length_deleted = true;
                }
            }
            _ => {}
        }
        true
    }

    pub(crate) fn materialize_native_fn_property(
        &mut self,
        realm: RealmId,
        nf_id: NativeFnId,
        key: PropKey,
    ) {
        if !matches!(key, PropKey::Atom(AtomId::NAME | AtomId::LENGTH)) {
            return;
        }
        let obj_proto = self.realms[realm.0 as usize].object_proto;
        let backing = self.heap.ensure_native_backing_object(nf_id, obj_proto);
        if self.heap.lookup_own_property_entry(backing, key).is_some() {
            return;
        }
        let (name_atom, length) = {
            let Some(entry) = self.heap.native_fn(nf_id) else {
                return;
            };
            if key == PropKey::Atom(AtomId::NAME) {
                if entry.name_deleted {
                    return;
                }
                (Some(entry.name), 0)
            } else {
                if entry.length_deleted {
                    return;
                }
                (None, entry.length as i32)
            }
        };
        let value = match name_atom {
            Some(atom) => {
                let name = self.atoms.get(atom).to_string();
                self.alloc_string_value(&name)
            }
            None => JsValue::from_int32(length),
        };
        self.heap.set_own_property_with_flags(
            backing,
            key,
            value,
            PropertyFlags(PropertyFlags::CONFIGURABLE),
        );
    }

    pub(crate) fn is_constructor_value(&self, val: JsValue) -> bool {
        if let Some(fid) = val.as_function() {
            return self.heap.functions.get(fid.0).is_constructor;
        }
        if let Some(nid) = val.as_native_fn() {
            return self.heap.native_fn(nid).is_some_and(|e| e.is_constructor);
        }
        if let Some(host_id) = val.as_host_object() {
            return self.host_is_constructor(host_id);
        }
        if let Some(obj_id) = val.as_object() {
            if let Some((target, _, _)) = crate::builtins::proxy_reflect::get_proxy(self, obj_id) {
                return self.is_constructor_value(target);
            }
        }
        false
    }

    pub(crate) fn close_iterator(&mut self, realm: RealmId, iter: JsValue) -> Result<(), VmError> {
        let return_atom = self.atoms.intern("return");
        let return_fn = self.get_value_prop_with_getter_key(realm, iter, return_atom.into())?;
        if return_fn.is_nullish() {
            return Ok(());
        }
        if !self.is_callable_value(return_fn) {
            return Err(VmError::TypeError(
                "iterator.return is not a function".into(),
            ));
        }
        let root = self.push_root(iter);
        self.push_root(return_fn);
        let result = self.call_value(realm, return_fn, iter, &[]);
        self.pop_roots(root);
        let result = result?;
        if !Self::is_object_like(result) {
            return Err(VmError::TypeError(
                "iterator return result is not an object".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn create_iterator(
        &mut self,
        realm: RealmId,
        iterable: JsValue,
    ) -> Result<JsValue, VmError> {
        let method = self.get_value_prop_with_getter_key(
            realm,
            iterable,
            PropKey::Symbol(SymbolId::ITERATOR),
        )?;
        if !self.is_callable_value(method) {
            return Err(VmError::TypeError("value is not iterable".into()));
        }
        let root = self.push_root(iterable);
        self.push_root(method);
        let result = self.call_value(realm, method, iterable, &[]);
        self.pop_roots(root);
        let iter = result?;
        if !Self::is_object_like(iter) {
            return Err(VmError::TypeError("iterator must be an object".into()));
        }
        Ok(iter)
    }

    pub(crate) fn create_async_iterator(
        &mut self,
        realm: RealmId,
        iterable: JsValue,
    ) -> Result<JsValue, VmError> {
        let method = self.get_value_prop_with_getter_key(
            realm,
            iterable,
            PropKey::Symbol(SymbolId::ASYNC_ITERATOR),
        )?;
        if method.is_nullish() {
            let sync_iter = self.create_iterator(realm, iterable)?;
            return self.create_async_from_sync_iterator(realm, sync_iter);
        }
        if !self.is_callable_value(method) {
            return Err(VmError::TypeError(
                "Symbol.asyncIterator is not a function".into(),
            ));
        }
        let root = self.push_root(iterable);
        self.push_root(method);
        let result = self.call_value(realm, method, iterable, &[]);
        self.pop_roots(root);
        let iter = result?;
        if !Self::is_object_like(iter) {
            return Err(VmError::TypeError(
                "async iterator must be an object".into(),
            ));
        }
        Ok(iter)
    }

    pub(crate) fn create_async_from_sync_iterator(
        &mut self,
        realm: RealmId,
        sync_iter: JsValue,
    ) -> Result<JsValue, VmError> {
        let next_fn = self.get_value_prop_with_getter_key(realm, sync_iter, AtomId::NEXT.into())?;
        if !self.is_callable_value(next_fn) {
            return Err(VmError::TypeError("iterator.next is not a function".into()));
        }
        let proto = self.realms[realm.0 as usize].async_from_sync_iterator_proto;
        let root = self.push_root(sync_iter);
        self.push_root(next_fn);
        let obj = self.heap.alloc_object_with_exotic(
            Some(proto),
            ExoticData::AsyncFromSyncIterator {
                iterator: sync_iter,
                next_method: next_fn,
            },
        );
        self.pop_roots(root);
        Ok(JsValue::from_object(obj))
    }

    /// Calls `iterator.next()` and validates the synchronous result object,
    /// without awaiting it. Used by `CallIteratorNext` (for-await lowering)
    /// and by sync iteration/yield*.
    pub(crate) fn call_iterator_next_raw(
        &mut self,
        realm: RealmId,
        iter: JsValue,
    ) -> Result<JsValue, VmError> {
        let next_fn = self.get_value_prop_with_getter_key(realm, iter, AtomId::NEXT.into())?;
        if !self.is_callable_value(next_fn) {
            return Err(VmError::TypeError("iterator.next is not a function".into()));
        }
        let root = self.push_root(iter);
        self.push_root(next_fn);
        let result = self.call_value(realm, next_fn, iter, &[]);
        self.pop_roots(root);
        let res = result?;
        if !Self::is_object_like(res) {
            return Err(VmError::TypeError(
                "iterator result is not an object".into(),
            ));
        }
        Ok(res)
    }

    pub(crate) fn iterator_next(
        &mut self,
        realm: RealmId,
        iter: JsValue,
    ) -> Result<(JsValue, bool), VmError> {
        let res = self.call_iterator_next_raw(realm, iter)?;
        let root = self.push_root(res);
        let outcome = (|| -> Result<(JsValue, bool), VmError> {
            let done_val = self.get_value_prop_with_getter_key(realm, res, AtomId::DONE.into())?;
            let done = self.is_truthy(done_val);
            let val = self.get_value_prop_with_getter_key(realm, res, AtomId::VALUE.into())?;
            Ok((val, done))
        })();
        self.pop_roots(root);
        outcome
    }

    pub(crate) fn collect_iterable(
        &mut self,
        realm: RealmId,
        iterable: JsValue,
    ) -> Result<Vec<JsValue>, VmError> {
        if let Some(arr_id) = iterable.as_array() {
            return Ok(self.heap.arrays.get(arr_id.0).elements.clone());
        }
        let iter = self.create_iterator(realm, iterable)?;
        let root_mark = self.push_root(iter);
        let mut out = Vec::new();
        let mut work = 0usize;
        loop {
            if let Err(e) = self.alloc_work_step(&mut work) {
                self.pop_roots(root_mark);
                return Err(e);
            }
            if (work & (WORK_TICK_INTERVAL - 1)) == 0 {
                let extra = out.len().saturating_mul(std::mem::size_of::<JsValue>());
                if let Err(e) = self.ensure_heap_bytes(extra) {
                    self.pop_roots(root_mark);
                    return Err(e);
                }
            }
            match self.iterator_next(realm, iter) {
                Ok((val, true)) => {
                    let _ = val;
                    break;
                }
                Ok((val, false)) => {
                    self.push_root(val);
                    out.push(val);
                }
                Err(e) => {
                    self.pop_roots(root_mark);
                    return Err(e);
                }
            }
        }
        self.pop_roots(root_mark);
        Ok(out)
    }

    pub(crate) fn function_has_own_prototype(&self, fn_id: FunctionId) -> bool {
        let proto_id = self.heap.functions.get(fn_id.0).proto_id;
        self.heap.protos[proto_id as usize].has_own_prototype()
    }

    fn function_has_special_own_property(&self, fn_id: FunctionId, key: PropKey) -> bool {
        let func = self.heap.functions.get(fn_id.0);
        match key {
            PropKey::Atom(AtomId::PROTOTYPE) => self.function_has_own_prototype(fn_id),
            PropKey::Atom(AtomId::NAME) => !func.name_deleted,
            PropKey::Atom(AtomId::LENGTH) => !func.length_deleted,
            _ => false,
        }
    }

    fn for_in_prototype(&mut self, realm: RealmId, value: JsValue) -> Result<JsValue, VmError> {
        let r = &self.realms[realm.0 as usize];
        if let Some(arr_id) = value.as_array() {
            return Ok(JsValue::from_object(
                self.array_prototype(realm, arr_id).unwrap_or(r.array_proto),
            ));
        }
        if value.is_string() {
            return Ok(JsValue::from_object(r.string_proto));
        }
        if value.is_number() {
            return Ok(JsValue::from_object(r.number_proto));
        }
        if value.is_bool() {
            return Ok(JsValue::from_object(r.boolean_proto));
        }
        if value.is_symbol() {
            return Ok(JsValue::from_object(r.symbol_proto));
        }
        if value.is_bigint() {
            return Ok(JsValue::from_object(r.bigint_proto));
        }
        crate::builtins::proxy_reflect::target_get_prototype(self, realm, value)
    }

    pub(crate) fn for_in_keys(
        &mut self,
        realm: RealmId,
        start: JsValue,
    ) -> Result<Vec<JsValue>, VmError> {
        let root_mark = self.roots.len();
        self.push_root(start);
        let result = (|| -> Result<Vec<JsValue>, VmError> {
            let mut keys = Vec::new();
            let mut seen: Vec<PropKey> = Vec::new();
            let mut current = start;
            let mut depth = 0usize;
            while !current.is_nullish() && depth < 1024 {
                depth += 1;
                self.push_root(current);
                let own_keys =
                    crate::builtins::proxy_reflect::own_property_keys(self, realm, current)?;
                for &k in &own_keys {
                    self.push_root(k);
                }
                for k in own_keys {
                    if k.is_symbol() {
                        continue;
                    }
                    let pk = self.value_to_prop_key(k);
                    if seen.contains(&pk) {
                        continue;
                    }
                    seen.push(pk);
                    let desc =
                        crate::builtins::proxy_reflect::target_own_desc(self, realm, current, pk)?;
                    if desc.is_some_and(|desc| desc.enumerable) {
                        keys.push(k);
                    }
                }
                current = self.for_in_prototype(realm, current)?;
            }
            Ok(keys)
        })();
        self.pop_roots(root_mark);
        result
    }

    pub(crate) fn object_value_from(
        &mut self,
        realm: RealmId,
        value: JsValue,
    ) -> Result<JsValue, VmError> {
        if Self::is_object_like(value) {
            return Ok(value);
        }
        if value.is_nullish() {
            return Err(VmError::TypeError(
                "Cannot convert undefined or null to object".into(),
            ));
        }
        if value.is_string() {
            return self.construct_string_wrapper(realm, &[value]);
        }
        let proto = {
            let realm_data = &self.realms[realm.0 as usize];
            if value.is_number() {
                realm_data.number_proto
            } else if value.is_bool() {
                realm_data.boolean_proto
            } else if value.is_symbol() {
                realm_data.symbol_proto
            } else if value.is_bigint() {
                realm_data.bigint_proto
            } else {
                realm_data.object_proto
            }
        };
        Ok(self.alloc_primitive_wrapper(realm, proto, value))
    }

    pub(crate) fn with_has_binding(
        &mut self,
        realm: RealmId,
        obj_val: JsValue,
        name: AtomId,
    ) -> Result<bool, VmError> {
        if !self.has_property_value(realm, obj_val, PropKey::Atom(name))? {
            return Ok(false);
        }
        let unscopables = self.get_value_prop_with_getter_key(
            realm,
            obj_val,
            PropKey::Symbol(SymbolId::UNSCOPABLES),
        )?;
        if Self::is_object_like(unscopables) {
            let blocked =
                self.get_value_prop_with_getter_key(realm, unscopables, PropKey::Atom(name))?;
            if self.is_truthy(blocked) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Implements `key in val` (and shared property-existence lookups) across
    /// objects, arrays, functions, native functions, host objects, and proxies.
    pub(crate) fn has_property_value(
        &mut self,
        realm: RealmId,
        val: JsValue,
        key: PropKey,
    ) -> Result<bool, VmError> {
        if let PropKey::Atom(atom) = key {
            if self.is_wrapper_internal_atom(atom) {
                return Ok(false);
            }
        }
        if let Some(obj_id) = val.as_object() {
            if crate::builtins::proxy_reflect::get_proxy(self, obj_id).is_some() {
                return crate::builtins::proxy_reflect::proxy_has(self, realm, obj_id, key);
            }
            if let Some(s) = self.string_wrapper_value(obj_id) {
                if self.string_own_key_exists(s, key) {
                    return Ok(true);
                }
            }
            return Ok(self.heap.has_property(obj_id, key));
        }
        if let Some(host_id) = val.as_host_object() {
            return self.host_has_property(realm, host_id, key);
        }
        if let Some(arr_id) = val.as_array() {
            if let Some(p) = self.heap.arrays.get(arr_id.0).props {
                if self.heap.has_property(p, key) {
                    return Ok(true);
                }
            }
            if let PropKey::Atom(atom) = key {
                if atom == AtomId::LENGTH {
                    return Ok(true);
                }
                if let Some(idx) = crate::heap::parse_canonical_index(self.atoms.get(atom)) {
                    let arr = self.heap.arrays.get(arr_id.0);
                    if idx < arr.elements.len() && !arr.is_hole(idx) {
                        return Ok(true);
                    }
                }
            }
            let arr_proto = self
                .array_prototype(realm, arr_id)
                .unwrap_or(self.realms[realm.0 as usize].array_proto);
            return Ok(self.heap.has_property(arr_proto, key));
        }
        if let Some(fn_id) = val.as_function() {
            if let Some(backing) = self.heap.functions.get(fn_id.0).backing_object {
                if self.heap.has_property(backing, key) {
                    return Ok(true);
                }
            }
            if self.function_has_special_own_property(fn_id, key) {
                return Ok(true);
            }
            let fn_proto = self.realms[realm.0 as usize].function_proto;
            return Ok(self.heap.has_property(fn_proto, key));
        }
        if let Some(nf_id) = val.as_native_fn() {
            let backing = self.heap.native_fn(nf_id).map(|entry| entry.backing_object);
            let Some(backing) = backing else {
                return Ok(false);
            };
            if let Some(backing) = backing {
                if self.heap.has_property(backing, key) {
                    return Ok(true);
                }
            }
            if matches!(key, PropKey::Atom(AtomId::NAME | AtomId::LENGTH)) {
                return Ok(true);
            }
            let fn_proto = self.realms[realm.0 as usize].function_proto;
            return Ok(self.heap.has_property(fn_proto, key));
        }
        Err(VmError::TypeError(
            "cannot use 'in' operator on primitive".into(),
        ))
    }

    pub fn get_value_prop_with_getter(
        &mut self,
        realm: RealmId,
        obj_val: JsValue,
        key: AtomId,
    ) -> Result<JsValue, VmError> {
        self.get_value_prop_with_getter_key(realm, obj_val, key.into())
    }

    pub fn get_value_prop_with_getter_key(
        &mut self,
        realm: RealmId,
        obj_val: JsValue,
        pk: PropKey,
    ) -> Result<JsValue, VmError> {
        if let Some(obj_id) = obj_val.as_object() {
            return self.get_object_prop_with_getter(realm, obj_id, pk);
        }
        if let Some(arr_id) = obj_val.as_array() {
            if pk == PropKey::Atom(AtomId::LENGTH) {
                return Ok(JsValue::from_int32(
                    self.heap.arrays.get(arr_id.0).elements.len() as i32,
                ));
            }
            if let PropKey::Atom(atom) = pk {
                if let Some(idx) = crate::heap::parse_canonical_index(self.atoms.get(atom)) {
                    let arr = self.heap.arrays.get(arr_id.0);
                    if idx < arr.elements.len() && !arr.is_hole(idx) {
                        return Ok(arr.elements[idx]);
                    }
                }
            }
            if let Some(p) = self.heap.arrays.get(arr_id.0).props {
                if self.heap.has_property(p, pk) {
                    return self.get_object_prop_with_receiver(realm, p, obj_val, pk);
                }
            }
            if let Some(arr_proto) = self.array_prototype(realm, arr_id) {
                return self.get_object_prop_with_receiver(realm, arr_proto, obj_val, pk);
            }
            return Ok(JsValue::UNDEFINED);
        }
        if obj_val.is_string() {
            if let Some(v) = self.string_own_value(obj_val, pk) {
                return Ok(v);
            }
            let str_proto = self.realms[realm.0 as usize].string_proto;
            return self.get_object_prop_with_receiver(realm, str_proto, obj_val, pk);
        }
        if obj_val.is_number() {
            let num_proto = self.realms[realm.0 as usize].number_proto;
            return self.get_object_prop_with_receiver(realm, num_proto, obj_val, pk);
        }
        if obj_val.is_bool() {
            let bool_proto = self.realms[realm.0 as usize].boolean_proto;
            return self.get_object_prop_with_receiver(realm, bool_proto, obj_val, pk);
        }
        if obj_val.is_symbol() {
            let sym_proto = self.realms[realm.0 as usize].symbol_proto;
            return self.get_object_prop_with_receiver(realm, sym_proto, obj_val, pk);
        }
        if obj_val.is_bigint() {
            let bi_proto = self.realms[realm.0 as usize].bigint_proto;
            return self.get_object_prop_with_receiver(realm, bi_proto, obj_val, pk);
        }
        if let Some(fn_id) = obj_val.as_function() {
            if pk == PropKey::Atom(AtomId::PROTOTYPE) && self.function_has_own_prototype(fn_id) {
                let proto = self.ensure_function_prototype(realm, fn_id);
                return Ok(JsValue::from_object(proto));
            }
            if let Some(backing) = self.heap.functions.get(fn_id.0).backing_object {
                if self.heap.has_property(backing, pk) {
                    return self.get_object_prop_with_receiver(realm, backing, obj_val, pk);
                }
            }
            if pk == PropKey::Atom(AtomId::NAME) {
                let func = self.heap.functions.get(fn_id.0);
                if func.name_deleted {
                    return Ok(JsValue::UNDEFINED);
                }
                let name_atom = func
                    .name_override
                    .or(self.heap.protos[func.proto_id as usize].name);
                let name = name_atom
                    .map(|a| self.atoms.get(a).to_string())
                    .unwrap_or_default();
                return Ok(self.alloc_string_value(&name));
            }
            if pk == PropKey::Atom(AtomId::LENGTH) {
                let func = self.heap.functions.get(fn_id.0);
                if func.length_deleted {
                    return Ok(JsValue::UNDEFINED);
                }
                let count = self.heap.protos[func.proto_id as usize].function_length as i32;
                return Ok(JsValue::from_int32(count));
            }
            let fn_proto = self.realms[realm.0 as usize].function_proto;
            return self.get_object_prop_with_receiver(realm, fn_proto, obj_val, pk);
        }
        if let Some(nf_id) = obj_val.as_native_fn() {
            let Some(entry) = self.heap.native_fn(nf_id) else {
                return Ok(JsValue::UNDEFINED);
            };
            if let Some(backing) = entry.backing_object {
                if self.heap.has_property(backing, pk) {
                    return self.get_object_prop_with_receiver(realm, backing, obj_val, pk);
                }
            }
            if pk == PropKey::Atom(AtomId::NAME) && !entry.name_deleted {
                let name = self.atoms.get(entry.name).to_string();
                return Ok(self.alloc_string_value(&name));
            }
            if pk == PropKey::Atom(AtomId::LENGTH) && !entry.length_deleted {
                return Ok(JsValue::from_int32(entry.length as i32));
            }
            let fn_proto = self.realms[realm.0 as usize].function_proto;
            return self.get_object_prop_with_receiver(realm, fn_proto, obj_val, pk);
        }
        if let Some(host_id) = obj_val.as_host_object() {
            return self.host_get_prop(realm, host_id, pk);
        }
        if obj_val.is_nullish() {
            let key_name = match pk {
                PropKey::Atom(atom) => self.atoms.get(atom).to_string(),
                PropKey::Symbol(symbol) => format!("Symbol({})", symbol.0),
            };
            return Err(VmError::TypeError(format!(
                "cannot read property '{key_name}' of null or undefined"
            )));
        }
        Ok(JsValue::UNDEFINED)
    }

    fn eval_get_prop(
        &mut self,
        realm: RealmId,
        proto_id: u32,
        ic_slot: usize,
        obj_val: JsValue,
        key: AtomId,
    ) -> Result<JsValue, VmError> {
        let pk: PropKey = key.into();
        if let Some(obj_id) = obj_val.as_object() {
            let rec = *self.heap.objects.get(obj_id.0);
            if rec.exotic != ObjectRecord::NO_EXOTIC {
                if let ExoticData::Proxy { .. } = self.heap.exotics.get(rec.exotic) {
                    return crate::builtins::proxy_reflect::proxy_get(
                        self, realm, obj_id, pk, obj_val,
                    );
                }
            }
            if self.string_wrapper_value(obj_id).is_some() {
                return self.get_object_prop_with_getter(realm, obj_id, pk);
            }
            if let Some(offset) = self.heap.feedback[proto_id as usize][ic_slot].lookup(rec.shape) {
                self.heap.ic_hits += 1;
                let val = self.heap.prop_slots.get(rec.slots.0).values[offset as usize];
                if val.is_tdz() {
                    return Err(VmError::ReferenceError(
                        "cannot access lexical variable before initialization".into(),
                    ));
                }
                return Ok(val);
            }
            self.heap.ic_misses += 1;
            if let Some(entry) = self.heap.shapes.lookup_entry(rec.shape, pk) {
                if !entry.flags.is_accessor() {
                    let val = self.heap.prop_slots.get(rec.slots.0).values[entry.offset as usize];
                    if val.is_tdz() {
                        return Err(VmError::ReferenceError(
                            "cannot access lexical variable before initialization".into(),
                        ));
                    }
                    self.heap.feedback[proto_id as usize][ic_slot].insert(rec.shape, entry.offset);
                    return Ok(val);
                }
            }
            return self.get_object_prop_with_getter(realm, obj_id, pk);
        }
        self.get_value_prop_with_getter(realm, obj_val, key)
    }

    fn eval_set_prop(
        &mut self,
        realm: RealmId,
        proto_id: u32,
        ic_slot: usize,
        obj_val: JsValue,
        key: AtomId,
        val: JsValue,
    ) -> Result<(), VmError> {
        let strict = self.heap.protos[proto_id as usize].is_strict;
        let pk: PropKey = key.into();
        if let Some(obj_id) = obj_val.as_object() {
            let rec = *self.heap.objects.get(obj_id.0);
            if rec.exotic != ObjectRecord::NO_EXOTIC {
                if let ExoticData::Proxy { .. } = self.heap.exotics.get(rec.exotic) {
                    let ok = crate::builtins::proxy_reflect::proxy_set(
                        self, realm, obj_id, pk, val, obj_val,
                    )?;
                    if ok || !strict {
                        return Ok(());
                    }
                    return Err(VmError::TypeError(
                        "Proxy set trap returned a falsy value".into(),
                    ));
                }
            }
            if self.is_module_namespace(realm, obj_id) {
                self.ordinary_set_property(realm, obj_id, obj_val, pk, val, strict)?;
                return Ok(());
            }
            if let Some(offset) = self.heap.feedback[proto_id as usize][ic_slot].lookup(rec.shape) {
                self.heap.ic_hits += 1;
                self.heap.write_barrier(val);
                self.heap.prop_slots.get_mut(rec.slots.0).values[offset as usize] = val;
                return Ok(());
            }
            self.heap.ic_misses += 1;
            let wrote = self.ordinary_set_property(realm, obj_id, obj_val, pk, val, strict)?;
            if wrote {
                let new_rec = *self.heap.objects.get(obj_id.0);
                if let Some(entry) = self.heap.shapes.lookup_entry(new_rec.shape, pk) {
                    if !entry.flags.is_accessor() && entry.flags.is_writable() {
                        self.heap.feedback[proto_id as usize][ic_slot]
                            .insert(new_rec.shape, entry.offset);
                    }
                }
            }
            Ok(())
        } else if let Some(arr_id) = obj_val.as_array() {
            if self.heap.arrays.get(arr_id.0).frozen {
                if strict {
                    return Err(VmError::TypeError(
                        "Cannot assign to read only property of frozen array".into(),
                    ));
                }
                return Ok(());
            }
            if key == AtomId::LENGTH {
                let n = to_number_strict(self, val);
                if !n.is_finite() || n < 0.0 || n.fract() != 0.0 || n > u32::MAX as f64 {
                    return Err(VmError::RangeError("Invalid array length".into()));
                }
                self.heap.arrays.get_mut(arr_id.0).set_len(n as usize);
                return Ok(());
            }
            let backing = self.heap.ensure_array_backing_object(arr_id);
            let _ = self.ordinary_set_property(realm, backing, obj_val, pk, val, strict)?;
            Ok(())
        } else if let Some(fn_id) = obj_val.as_function() {
            self.set_function_property(realm, fn_id, pk, val, strict)
        } else if let Some(nf_id) = obj_val.as_native_fn() {
            self.set_native_function_property(realm, nf_id, pk, val, strict)
        } else if let Some(host_id) = obj_val.as_host_object() {
            self.host_set_prop(realm, host_id, pk, val, strict)
        } else if obj_val.is_nullish() {
            Err(VmError::TypeError(format!(
                "cannot set property '{}' of null or undefined",
                self.atoms.get(key)
            )))
        } else if strict {
            Err(VmError::TypeError(
                "Cannot create property on a primitive value".into(),
            ))
        } else {
            Ok(())
        }
    }

    fn eval_get_elem(
        &mut self,
        realm: RealmId,
        obj_val: JsValue,
        key_val: JsValue,
    ) -> Result<JsValue, VmError> {
        if let Some(arr_id) = obj_val.as_array() {
            if let Some(idx) = key_val.as_int32() {
                if idx >= 0 {
                    let arr = self.heap.arrays.get(arr_id.0);
                    if (idx as usize) < arr.elements.len() && !arr.is_hole(idx as usize) {
                        return Ok(arr.elements[idx as usize]);
                    }
                } else {
                    return Ok(JsValue::UNDEFINED);
                }
            }
            let key = self.value_to_prop_key(key_val);
            if key == PropKey::Atom(AtomId::LENGTH) {
                return Ok(JsValue::from_int32(
                    self.heap.arrays.get(arr_id.0).elements.len() as i32,
                ));
            }
            if let PropKey::Atom(atom) = key {
                if let Some(idx) = crate::heap::parse_canonical_index(self.atoms.get(atom)) {
                    let arr = self.heap.arrays.get(arr_id.0);
                    if idx < arr.elements.len() && !arr.is_hole(idx) {
                        return Ok(arr.elements[idx]);
                    }
                }
            }
            if let Some(p) = self.heap.arrays.get(arr_id.0).props {
                if self.heap.has_property(p, key) {
                    return self.get_object_prop_with_receiver(realm, p, obj_val, key);
                }
            }
            if let Some(arr_proto) = self.array_prototype(realm, arr_id) {
                return self.get_object_prop_with_receiver(realm, arr_proto, obj_val, key);
            }
            return Ok(JsValue::UNDEFINED);
        }
        if let Some(obj_id) = obj_val.as_object() {
            if let Some(rec) = crate::builtins::typed_array::get_typed_array(self, obj_id) {
                if let Some(idx) = self.as_array_index(key_val) {
                    if idx < 0 {
                        return Ok(JsValue::UNDEFINED);
                    }
                    return Ok(crate::builtins::typed_array::read_ta_elem_mut(
                        self,
                        rec,
                        idx as usize,
                    ));
                }
            }
            let key = self.value_to_prop_key(key_val);
            return self.get_object_prop_with_getter(realm, obj_id, key);
        }
        if let Some(host_id) = obj_val.as_host_object() {
            let key = self.value_to_prop_key(key_val);
            return self.host_get_prop(realm, host_id, key);
        }
        if obj_val.is_nullish() {
            return Err(VmError::TypeError(
                "cannot read element of null or undefined".into(),
            ));
        }
        let key = self.value_to_prop_key(key_val);
        self.get_value_prop_with_getter_key(realm, obj_val, key)
    }

    fn eval_set_elem(
        &mut self,
        realm: RealmId,
        obj_val: JsValue,
        key_val: JsValue,
        val: JsValue,
        strict: bool,
    ) -> Result<(), VmError> {
        if let Some(arr_id) = obj_val.as_array() {
            if self.heap.arrays.get(arr_id.0).frozen {
                if strict {
                    return Err(VmError::TypeError(
                        "Cannot assign to read only property of frozen array".into(),
                    ));
                }
                return Ok(());
            }
            if let Some(idx) = key_val.as_int32() {
                if idx >= 0 {
                    let i = idx as usize;
                    self.heap.write_barrier(val);
                    self.heap.arrays.get_mut(arr_id.0).set_index(i, val);
                }
                return Ok(());
            }
            let key = self.value_to_prop_key(key_val);
            if key == PropKey::Atom(AtomId::LENGTH) {
                let n = to_number_strict(self, val);
                if !n.is_finite() || n < 0.0 || n.fract() != 0.0 || n > u32::MAX as f64 {
                    return Err(VmError::RangeError("Invalid array length".into()));
                }
                self.heap.arrays.get_mut(arr_id.0).set_len(n as usize);
                return Ok(());
            }
            if let PropKey::Atom(atom) = key {
                if let Some(i) = crate::heap::parse_canonical_index(self.atoms.get(atom)) {
                    self.heap.write_barrier(val);
                    self.heap.arrays.get_mut(arr_id.0).set_index(i, val);
                    return Ok(());
                }
            }
            let backing = self.heap.ensure_array_backing_object(arr_id);
            let _ = self.ordinary_set_property(realm, backing, obj_val, key, val, strict)?;
            return Ok(());
        }
        if let Some(obj_id) = obj_val.as_object() {
            if let Some(rec) = crate::builtins::typed_array::get_typed_array(self, obj_id) {
                if let Some(idx) = self.as_array_index(key_val) {
                    if idx >= 0 {
                        crate::builtins::typed_array::write_ta_elem(self, rec, idx as usize, val);
                    }
                    return Ok(());
                }
            }
            let key = self.value_to_prop_key(key_val);
            return self.set_object_prop_with_setter_checked(realm, obj_id, key, val, strict);
        }
        if let Some(host_id) = obj_val.as_host_object() {
            let key = self.value_to_prop_key(key_val);
            return self.host_set_prop(realm, host_id, key, val, strict);
        }
        if let Some(fn_id) = obj_val.as_function() {
            let key = self.value_to_prop_key(key_val);
            return self.set_function_property(realm, fn_id, key, val, strict);
        }
        if let Some(nf_id) = obj_val.as_native_fn() {
            let key = self.value_to_prop_key(key_val);
            return self.set_native_function_property(realm, nf_id, key, val, strict);
        }
        if obj_val.is_nullish() {
            return Err(VmError::TypeError(
                "cannot set element of null or undefined".into(),
            ));
        }
        if strict {
            return Err(VmError::TypeError(
                "Cannot create property on a primitive value".into(),
            ));
        }
        Ok(())
    }

    fn push_host_trace_roots(&mut self, rc: &Rc<RefCell<dyn HostObject>>) -> usize {
        let mark = self.roots.len();
        if let Ok(guard) = rc.try_borrow() {
            let mut sink = TempRootSink(&mut self.roots);
            guard.trace(&mut sink);
        }
        mark
    }

    fn host_internal_prototype(
        &self,
        realm: RealmId,
        rc: &Rc<RefCell<dyn HostObject>>,
    ) -> Option<ObjectId> {
        let guard = rc.try_borrow().ok()?;
        if let Some(proto) = guard.prototype(self, realm) {
            return Some(proto);
        }
        if guard.is_callable() {
            return self
                .realms
                .get(realm.0 as usize)
                .filter(|data| !data.destroyed)
                .map(|data| data.function_proto);
        }
        None
    }

    pub(crate) fn host_prototype(&self, realm: RealmId, host_id: HostObjectId) -> Option<ObjectId> {
        let rc = self.heap.host_objects.get(host_id.0);
        self.host_internal_prototype(realm, rc)
    }

    pub(crate) fn host_is_callable(&self, host_id: HostObjectId) -> bool {
        self.heap
            .host_objects
            .get(host_id.0)
            .try_borrow()
            .map(|host| host.is_callable())
            .unwrap_or(false)
    }

    pub(crate) fn host_is_constructor(&self, host_id: HostObjectId) -> bool {
        self.heap
            .host_objects
            .get(host_id.0)
            .try_borrow()
            .map(|host| host.is_constructor())
            .unwrap_or(false)
    }

    pub(crate) fn host_is_extensible(&self, host_id: HostObjectId) -> bool {
        self.heap
            .host_objects
            .get(host_id.0)
            .try_borrow()
            .map(|host| host.is_extensible())
            .unwrap_or(false)
    }

    pub(crate) fn host_prevent_extensions(&mut self, host_id: HostObjectId) -> bool {
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        let result = match rc.try_borrow_mut() {
            Ok(mut host) => host.prevent_extensions(),
            Err(_) => false,
        };
        result
    }

    pub(crate) fn host_freeze(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
    ) -> Result<bool, VmError> {
        let mark = self.push_root(JsValue::from_host_object(host_id));
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        self.push_host_trace_roots(&rc);
        let res = {
            let mut guard = rc.borrow_mut();
            guard.freeze(self, realm)
        };
        self.pop_roots(mark);
        res
    }

    pub(crate) fn host_seal(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
    ) -> Result<bool, VmError> {
        let mark = self.push_root(JsValue::from_host_object(host_id));
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        self.push_host_trace_roots(&rc);
        let res = {
            let mut guard = rc.borrow_mut();
            guard.seal(self, realm)
        };
        self.pop_roots(mark);
        res
    }

    pub(crate) fn host_is_frozen(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
    ) -> Result<bool, VmError> {
        let mark = self.push_root(JsValue::from_host_object(host_id));
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        self.push_host_trace_roots(&rc);
        let res = {
            let guard = rc.borrow();
            guard.is_frozen(self, realm)
        };
        self.pop_roots(mark);
        res
    }

    pub(crate) fn host_is_sealed(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
    ) -> Result<bool, VmError> {
        let mark = self.push_root(JsValue::from_host_object(host_id));
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        self.push_host_trace_roots(&rc);
        let res = {
            let guard = rc.borrow();
            guard.is_sealed(self, realm)
        };
        self.pop_roots(mark);
        res
    }

    pub(crate) fn prop_key_to_value(&mut self, key: PropKey) -> JsValue {
        match key {
            PropKey::Atom(atom) => {
                let s = self.atoms.get(atom).to_string();
                self.alloc_string_value(&s)
            }
            PropKey::Symbol(sym) => JsValue::from_symbol(sym),
        }
    }

    pub(crate) fn host_get_prop_key_raw(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
        key: PropKey,
    ) -> Result<Option<JsValue>, VmError> {
        let mark = self.push_root(JsValue::from_host_object(host_id));
        if let PropKey::Symbol(sym) = key {
            self.push_root(JsValue::from_symbol(sym));
        }
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        self.push_host_trace_roots(&rc);
        let res = {
            let guard = rc.borrow();
            guard.get_prop_key(self, realm, key)
        };
        self.pop_roots(mark);
        res
    }

    pub(crate) fn host_own_property_descriptor(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
        key: PropKey,
    ) -> Result<Option<HostPropertyDescriptor>, VmError> {
        let mark = self.push_root(JsValue::from_host_object(host_id));
        if let PropKey::Symbol(sym) = key {
            self.push_root(JsValue::from_symbol(sym));
        }
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        self.push_host_trace_roots(&rc);
        let res = {
            let guard = rc.borrow();
            guard.get_own_property_descriptor(self, realm, key)
        };
        self.pop_roots(mark);
        res
    }

    pub(crate) fn host_own_keys(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
    ) -> Result<Vec<PropKey>, VmError> {
        let mark = self.push_root(JsValue::from_host_object(host_id));
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        self.push_host_trace_roots(&rc);
        let res = {
            let guard = rc.borrow();
            guard.own_keys(self, realm)
        };
        let keys = match res {
            Ok(keys) => keys,
            Err(err) => {
                self.pop_roots(mark);
                return Err(err);
            }
        };
        let mut out = Vec::with_capacity(keys.len());
        for key in keys {
            match key {
                PropKey::Atom(atom) => {
                    if self.atoms.get(atom).starts_with('\0') {
                        continue;
                    }
                }
                PropKey::Symbol(sym) => {
                    if self.heap.symbol_entry(sym).is_none() {
                        continue;
                    }
                }
            }
            if !out.contains(&key) {
                out.push(key);
            }
        }
        self.pop_roots(mark);
        Ok(out)
    }

    pub(crate) fn host_enumerable_own_keys(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
        include_symbols: bool,
    ) -> Result<Vec<PropKey>, VmError> {
        let keys = self.host_own_keys(realm, host_id)?;
        let mark = self.roots.len();
        for key in &keys {
            if let PropKey::Symbol(sym) = key {
                self.push_root(JsValue::from_symbol(*sym));
            }
        }
        let res = (|| -> Result<Vec<PropKey>, VmError> {
            let mut out = Vec::new();
            for &key in &keys {
                if !include_symbols && matches!(key, PropKey::Symbol(_)) {
                    continue;
                }
                let Some(desc) = self.host_own_property_descriptor(realm, host_id, key)? else {
                    continue;
                };
                if desc.enumerable.unwrap_or(false) {
                    out.push(key);
                }
            }
            Ok(out)
        })();
        self.pop_roots(mark);
        res
    }

    pub(crate) fn host_has_property(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
        key: PropKey,
    ) -> Result<bool, VmError> {
        let mark = self.push_root(JsValue::from_host_object(host_id));
        if let PropKey::Symbol(sym) = key {
            self.push_root(JsValue::from_symbol(sym));
        }
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        self.push_host_trace_roots(&rc);
        let res = (|| -> Result<bool, VmError> {
            let own = {
                let guard = rc.borrow();
                guard.has_property(self, realm, key)?
            };
            if own {
                return Ok(true);
            }
            if let Some(proto_id) = self.host_internal_prototype(realm, &rc) {
                return Ok(self.heap.has_property(proto_id, key));
            }
            Ok(false)
        })();
        self.pop_roots(mark);
        res
    }

    pub(crate) fn host_delete_property(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
        key: PropKey,
    ) -> Result<bool, VmError> {
        let mark = self.push_root(JsValue::from_host_object(host_id));
        if let PropKey::Symbol(sym) = key {
            self.push_root(JsValue::from_symbol(sym));
        }
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        self.push_host_trace_roots(&rc);
        let res = {
            let mut guard = rc.borrow_mut();
            guard.delete_own_property(self, realm, key)
        };
        self.pop_roots(mark);
        res
    }

    pub(crate) fn host_define_own_property(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
        key: PropKey,
        desc: &HostPropertyDescriptor,
    ) -> Result<bool, VmError> {
        let mark = self.push_root(JsValue::from_host_object(host_id));
        if let PropKey::Symbol(sym) = key {
            self.heap.write_barrier(JsValue::from_symbol(sym));
            self.push_root(JsValue::from_symbol(sym));
        }
        for value in [desc.value, desc.get, desc.set].into_iter().flatten() {
            self.heap.write_barrier(value);
            self.push_root(value);
        }
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        self.push_host_trace_roots(&rc);
        let res = {
            let mut guard = rc.borrow_mut();
            guard.define_own_property(self, realm, key, desc)
        };
        self.pop_roots(mark);
        res
    }

    pub(crate) fn host_call_object(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
        this_val: JsValue,
        args: &[JsValue],
    ) -> Result<JsValue, VmError> {
        let callee = JsValue::from_host_object(host_id);
        let mark = self.push_root(callee);
        self.push_root(this_val);
        for &arg in args {
            self.push_root(arg);
        }
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        self.push_host_trace_roots(&rc);
        let res = {
            let mut guard = rc.borrow_mut();
            if guard.is_callable() {
                guard.call(self, realm, this_val, args)
            } else {
                Err(VmError::TypeError(format!(
                    "{} is not callable",
                    guard.type_name()
                )))
            }
        };
        self.pop_roots(mark);
        res
    }

    pub(crate) fn host_construct_object(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
        args: &[JsValue],
        new_target: JsValue,
    ) -> Result<JsValue, VmError> {
        let callee = JsValue::from_host_object(host_id);
        let mark = self.push_root(callee);
        self.push_root(new_target);
        for &arg in args {
            self.push_root(arg);
        }
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        self.push_host_trace_roots(&rc);
        let res = {
            let mut guard = rc.borrow_mut();
            if guard.is_constructor() {
                guard.construct(self, realm, args, new_target)
            } else {
                Err(VmError::TypeError(format!(
                    "{} is not a constructor",
                    guard.type_name()
                )))
            }
        };
        self.pop_roots(mark);
        res
    }

    pub(crate) fn host_get_prop(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
        key: PropKey,
    ) -> Result<JsValue, VmError> {
        let host_val = JsValue::from_host_object(host_id);
        let root_mark = self.push_root(host_val);
        if let PropKey::Symbol(sym) = key {
            self.push_root(JsValue::from_symbol(sym));
        }
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        self.push_host_trace_roots(&rc);
        let res = (|| -> Result<JsValue, VmError> {
            let desc = {
                let guard = rc.borrow();
                guard.get_own_property_descriptor(self, realm, key)?
            };
            if let Some(desc) = desc {
                if desc.is_accessor() {
                    let getter = desc.get.unwrap_or(JsValue::UNDEFINED);
                    if getter.is_undefined() {
                        return Ok(JsValue::UNDEFINED);
                    }
                    let getter_mark = self.roots.len();
                    self.push_root(getter);
                    let out = if self.is_callable_value(getter) {
                        self.call_value(realm, getter, host_val, &[])
                    } else {
                        Err(VmError::TypeError(
                            "host property getter is not callable".into(),
                        ))
                    };
                    self.pop_roots(getter_mark);
                    return out;
                }
                if let Some(value) = desc.value {
                    return Ok(value);
                }
                let raw = {
                    let guard = rc.borrow();
                    guard.get_prop_key(self, realm, key)?
                };
                return Ok(raw.unwrap_or(JsValue::UNDEFINED));
            }
            let raw = {
                let guard = rc.borrow();
                guard.get_prop_key(self, realm, key)?
            };
            if let Some(value) = raw {
                return Ok(value);
            }
            if let Some(proto_id) = self.host_internal_prototype(realm, &rc) {
                if let Some((entry_val, flags)) = self.heap.lookup_property_entry(proto_id, key) {
                    if flags.is_accessor() {
                        let getter = entry_val
                            .as_accessor()
                            .map(|id| self.heap.accessors.get(id.0).getter)
                            .unwrap_or(JsValue::UNDEFINED);
                        if self.is_callable_value(getter) {
                            let getter_mark = self.roots.len();
                            self.push_root(getter);
                            let out = self.call_value(realm, getter, host_val, &[]);
                            self.pop_roots(getter_mark);
                            return out;
                        }
                        return Ok(JsValue::UNDEFINED);
                    }
                    return Ok(entry_val);
                }
            }
            Ok(JsValue::UNDEFINED)
        })();
        self.pop_roots(root_mark);
        res
    }

    pub(crate) fn host_set_prop_status(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
        key: PropKey,
        val: JsValue,
    ) -> Result<bool, VmError> {
        self.heap.write_barrier(val);
        let host_val = JsValue::from_host_object(host_id);
        let root_mark = self.push_root(host_val);
        if let PropKey::Symbol(sym) = key {
            self.heap.write_barrier(JsValue::from_symbol(sym));
            self.push_root(JsValue::from_symbol(sym));
        }
        self.push_root(val);
        let rc = Rc::clone(self.heap.host_objects.get(host_id.0));
        self.push_host_trace_roots(&rc);
        let res = (|| -> Result<bool, VmError> {
            let desc = {
                let guard = rc.borrow();
                guard.get_own_property_descriptor(self, realm, key)?
            };
            if let Some(desc) = desc {
                if desc.is_accessor() {
                    let setter = desc.set.unwrap_or(JsValue::UNDEFINED);
                    if setter.is_undefined() {
                        return Ok(false);
                    }
                    let setter_mark = self.roots.len();
                    self.push_root(setter);
                    let out = if self.is_callable_value(setter) {
                        self.call_value(realm, setter, host_val, &[val])
                            .map(|_| true)
                    } else {
                        Err(VmError::TypeError(
                            "host property setter is not callable".into(),
                        ))
                    };
                    self.pop_roots(setter_mark);
                    return out;
                }
                if !desc.writable.unwrap_or(false) {
                    return Ok(false);
                }
                let wrote = {
                    let mut guard = rc.borrow_mut();
                    guard.set_prop_key(self, realm, key, val)?
                };
                if wrote {
                    return Ok(true);
                }
                let fallback = HostPropertyDescriptor {
                    value: Some(val),
                    writable: desc.writable,
                    get: None,
                    set: None,
                    enumerable: desc.enumerable,
                    configurable: desc.configurable,
                };
                let defined = {
                    let mut guard = rc.borrow_mut();
                    guard.define_own_property(self, realm, key, &fallback)?
                };
                return Ok(defined);
            }
            let wrote = {
                let mut guard = rc.borrow_mut();
                guard.set_prop_key(self, realm, key, val)?
            };
            if wrote {
                return Ok(true);
            }
            let (extensible, proto_opt) = {
                let guard = rc.borrow();
                (guard.is_extensible(), guard.prototype(self, realm))
            };
            if let Some(proto_id) = proto_opt {
                if let Some((entry_val, flags)) = self.heap.lookup_property_entry(proto_id, key) {
                    if flags.is_accessor() {
                        let setter = entry_val
                            .as_accessor()
                            .map(|id| self.heap.accessors.get(id.0).setter)
                            .unwrap_or(JsValue::UNDEFINED);
                        if setter.is_undefined() {
                            return Ok(false);
                        }
                        let setter_mark = self.roots.len();
                        self.push_root(setter);
                        let out = if self.is_callable_value(setter) {
                            self.call_value(realm, setter, host_val, &[val])
                                .map(|_| true)
                        } else {
                            Err(VmError::TypeError(
                                "host property setter is not callable".into(),
                            ))
                        };
                        self.pop_roots(setter_mark);
                        return out;
                    }
                    if !flags.is_writable() {
                        return Ok(false);
                    }
                }
            }
            if !extensible {
                return Ok(false);
            }
            let new_desc = HostPropertyDescriptor::data(val);
            let defined = {
                let mut guard = rc.borrow_mut();
                guard.define_own_property(self, realm, key, &new_desc)?
            };
            Ok(defined)
        })();
        self.pop_roots(root_mark);
        res
    }

    pub(crate) fn host_set_prop(
        &mut self,
        realm: RealmId,
        host_id: HostObjectId,
        key: PropKey,
        val: JsValue,
        strict: bool,
    ) -> Result<(), VmError> {
        let ok = self.host_set_prop_status(realm, host_id, key, val)?;
        if ok || !strict {
            Ok(())
        } else {
            Err(VmError::TypeError(
                "Cannot set property on host object".into(),
            ))
        }
    }

    pub(crate) fn ensure_function_prototype(
        &mut self,
        realm: RealmId,
        fn_id: FunctionId,
    ) -> ObjectId {
        let fn_realm = self.heap.functions.get(fn_id.0).realm;
        let realm = if self.is_realm_alive(fn_realm) {
            fn_realm
        } else {
            realm
        };
        let proto_id = self.heap.functions.get(fn_id.0).proto_id;
        let (is_generator, is_async) = {
            let p = &self.heap.protos[proto_id as usize];
            (p.is_generator, p.is_async)
        };
        let r = &self.realms[realm.0 as usize];
        let base_proto = if is_generator {
            if is_async {
                r.async_generator_proto
            } else {
                r.generator_proto
            }
        } else {
            r.object_proto
        };
        self.heap.ensure_fn_prototype(fn_id, base_proto)
    }

    pub(crate) fn prototype_from_constructor(
        &mut self,
        realm: RealmId,
        ctor: JsValue,
        default_proto: ObjectId,
    ) -> Result<ObjectId, VmError> {
        Ok(self
            .get_ctor_prototype(realm, ctor)?
            .unwrap_or(default_proto))
    }

    /// Returns the prototype used for property lookup on an array exotic.
    /// Array subclasses store their prototype on the backing object; plain
    /// arrays fall back to the realm's intrinsic Array.prototype.
    pub(crate) fn array_prototype(&self, realm: RealmId, arr_id: ArrayId) -> Option<ObjectId> {
        if let Some(props) = self.heap.arrays.get(arr_id.0).props {
            let shape = self.heap.objects.get(props.0).shape;
            if let Some(proto) = self.heap.shapes.get(shape).prototype {
                return Some(proto);
            }
        }
        Some(self.realms[realm.0 as usize].array_proto)
    }

    pub(crate) fn set_array_prototype(&mut self, arr_id: ArrayId, prototype: Option<ObjectId>) {
        if let Some(props) = self.heap.arrays.get(arr_id.0).props {
            self.heap.set_object_prototype(props, prototype);
        } else {
            self.heap
                .ensure_array_backing_object_with_proto(arr_id, prototype);
        }
    }

    pub(crate) fn get_ctor_prototype(
        &mut self,
        realm: RealmId,
        ctor: JsValue,
    ) -> Result<Option<ObjectId>, VmError> {
        if let Some(fn_id) = ctor.as_function() {
            if self.function_has_own_prototype(fn_id) {
                return Ok(Some(self.ensure_function_prototype(realm, fn_id)));
            }
            return Ok(self.heap.functions.get(fn_id.0).prototype_prop);
        }
        if let Some(nf_id) = ctor.as_native_fn() {
            if let Some(entry) = self.heap.native_fn(nf_id) {
                if let NativeKind::Bound { target, .. } = entry.kind.clone() {
                    return self.get_ctor_prototype(realm, target);
                }
                if let Some(backing) = entry.backing_object {
                    return Ok(self
                        .heap
                        .get_property(backing, AtomId::PROTOTYPE)
                        .as_object());
                }
            }
        }
        if let Some(host_id) = ctor.as_host_object() {
            let proto = self.host_get_prop(realm, host_id, AtomId::PROTOTYPE.into())?;
            return Ok(proto.as_object());
        }
        Ok(None)
    }

    fn is_in_proto_chain(&self, obj_id: ObjectId, target_proto: ObjectId) -> bool {
        let mut cur = self
            .heap
            .shapes
            .get(self.heap.objects.get(obj_id.0).shape)
            .prototype;
        let mut hops = 0usize;
        while let Some(id) = cur {
            if id == target_proto {
                return true;
            }
            if hops > 1024 {
                break;
            }
            cur = self
                .heap
                .shapes
                .get(self.heap.objects.get(id.0).shape)
                .prototype;
            hops += 1;
        }
        false
    }

    pub fn is_truthy(&self, v: JsValue) -> bool {
        if self.is_html_dda(v) {
            return false;
        }
        if let Some(b) = v.is_truthy_non_string() {
            return b;
        }
        if let Some(bi) = v.as_bigint() {
            return !self.heap.bigints.get(bi.0).is_zero();
        }
        self.string_len_utf16(v) > 0
    }

    pub(crate) fn string_wrapper_value(&self, obj_id: ObjectId) -> Option<JsValue> {
        self.heap
            .lookup_own_property_entry(obj_id, self.string_object_atom.into())
            .map(|(value, _)| value)
    }

    pub(crate) fn primitive_wrapper_value(&self, obj_id: ObjectId) -> Option<JsValue> {
        self.heap
            .lookup_own_property_entry(obj_id, self.primitive_object_atom.into())
            .map(|(value, _)| value)
    }

    pub(crate) fn is_wrapper_internal_atom(&self, atom: AtomId) -> bool {
        atom == self.primitive_object_atom || atom == self.string_object_atom
    }

    pub(crate) fn set_primitive_wrapper_value(&mut self, obj_id: ObjectId, value: JsValue) {
        self.heap.write_barrier(value);
        self.heap.set_own_property_with_flags(
            obj_id,
            self.primitive_object_atom.into(),
            value,
            PropertyFlags(0),
        );
    }

    pub(crate) fn alloc_primitive_wrapper(
        &mut self,
        _realm: RealmId,
        proto: ObjectId,
        value: JsValue,
    ) -> JsValue {
        let _ = self.gc_safepoint();
        let obj = self.heap.alloc_object(Some(proto));
        let obj_val = JsValue::from_object(obj);
        self.set_primitive_wrapper_value(obj, value);
        obj_val
    }

    pub(crate) fn string_own_key_exists(&self, string_val: JsValue, key: PropKey) -> bool {
        match key {
            PropKey::Atom(AtomId::LENGTH) => true,
            PropKey::Atom(atom) => {
                let Some(idx) = crate::heap::parse_canonical_index(self.atoms.get(atom)) else {
                    return false;
                };
                idx < self.string_len_utf16(string_val)
            }
            PropKey::Symbol(_) => false,
        }
    }

    pub(crate) fn string_own_value(
        &mut self,
        string_val: JsValue,
        key: PropKey,
    ) -> Option<JsValue> {
        match key {
            PropKey::Atom(AtomId::LENGTH) => {
                Some(JsValue::from_int32(self.string_len_utf16(string_val) as i32))
            }
            PropKey::Atom(atom) => {
                let idx = crate::heap::parse_canonical_index(self.atoms.get(atom))?;
                let units = crate::string::js_string_utf16(self, string_val)
                    .unwrap_or_else(|| self.format_value(string_val).encode_utf16().collect());
                let &unit = units.get(idx)?;
                Some(crate::string::alloc_js_string_utf16(self, &[unit]))
            }
            PropKey::Symbol(_) => None,
        }
    }

    pub fn string_len_utf16(&self, v: JsValue) -> usize {
        if let Some((_, len)) = v.as_inline_ascii_bytes() {
            len
        } else if let Some(atom) = v.as_atom_str() {
            match self.atoms.utf16_units(atom) {
                Some(units) => units.len(),
                None => self.atoms.get(atom).encode_utf16().count(),
            }
        } else if let Some(sid) = v.as_heap_str() {
            self.heap.strings.get(sid.0).len_utf16()
        } else {
            0
        }
    }

    pub fn strings_equal(&self, a: JsValue, b: JsValue) -> bool {
        if a.raw_bits() == b.raw_bits() {
            return true;
        }
        if let Some(atom) = a.as_atom_str() {
            if let Some(units) = self.atoms.utf16_units(atom) {
                let units = units.to_vec();
                return crate::string::js_string_utf16(self, b)
                    .map(|b_units| b_units == units)
                    .unwrap_or(false);
            }
        }
        if let Some(atom) = b.as_atom_str() {
            if let Some(units) = self.atoms.utf16_units(atom) {
                let units = units.to_vec();
                return crate::string::js_string_utf16(self, a)
                    .map(|a_units| a_units == units)
                    .unwrap_or(false);
            }
        }
        match (a.as_inline_ascii_bytes(), b.as_inline_ascii_bytes()) {
            (Some((ab, al)), Some((bb, bl))) => return ab[..al] == bb[..bl],
            (Some((ab, al)), None) => {
                let s = std::str::from_utf8(&ab[..al]).unwrap_or("");
                if let Some(atom) = b.as_atom_str() {
                    return self.atoms.get(atom) == s;
                }
                if let Some(sid) = b.as_heap_str() {
                    return self.heap.strings.get(sid.0).eq_str(s);
                }
                return false;
            }
            (None, Some((bb, bl))) => {
                let s = std::str::from_utf8(&bb[..bl]).unwrap_or("");
                if let Some(atom) = a.as_atom_str() {
                    return self.atoms.get(atom) == s;
                }
                if let Some(sid) = a.as_heap_str() {
                    return self.heap.strings.get(sid.0).eq_str(s);
                }
                return false;
            }
            (None, None) => {}
        }
        if let Some(aa) = a.as_atom_str() {
            let sa = self.atoms.get(aa);
            if let Some(ba) = b.as_atom_str() {
                return aa == ba || sa == self.atoms.get(ba);
            }
            if let Some(sid) = b.as_heap_str() {
                return self.heap.strings.get(sid.0).eq_str(sa);
            }
            return false;
        }
        if let Some(sid_a) = a.as_heap_str() {
            if let Some(ba) = b.as_atom_str() {
                return self.heap.strings.get(sid_a.0).eq_str(self.atoms.get(ba));
            }
            if let Some(sid_b) = b.as_heap_str() {
                return self.heap.strings.get(sid_a.0) == self.heap.strings.get(sid_b.0);
            }
        }
        false
    }

    pub fn strict_eq(&self, a: JsValue, b: JsValue) -> bool {
        if a.is_number() && b.is_number() {
            return a.as_number().unwrap() == b.as_number().unwrap();
        }
        if let (Some(ax), Some(by)) = (a.as_bigint(), b.as_bigint()) {
            return self.heap.bigints.get(ax.0) == self.heap.bigints.get(by.0);
        }
        if a.is_string() && b.is_string() {
            return self.strings_equal(a, b);
        }
        a.raw_bits() == b.raw_bits()
    }

    pub fn abstract_eq(&self, a: JsValue, b: JsValue) -> bool {
        if (a.is_nullish() || self.is_html_dda(a)) && (b.is_nullish() || self.is_html_dda(b)) {
            return true;
        }
        if (a.is_number() && b.is_number())
            || (a.is_string() && b.is_string())
            || (a.is_bigint() && b.is_bigint())
        {
            return self.strict_eq(a, b);
        }
        if let (Some(bi), Some(n)) = (a.as_bigint(), b.as_number()) {
            return self.heap.bigints.get(bi.0).cmp_f64(n) == Some(std::cmp::Ordering::Equal);
        }
        if let (Some(n), Some(bi)) = (a.as_number(), b.as_bigint()) {
            return self.heap.bigints.get(bi.0).cmp_f64(n) == Some(std::cmp::Ordering::Equal);
        }
        if let (Some(bi), true) = (a.as_bigint(), b.is_string()) {
            if let Ok(other) = JsBigInt::parse_str(&self.format_value(b)) {
                return self.heap.bigints.get(bi.0) == &other;
            }
            return false;
        }
        if let (true, Some(bi)) = (a.is_string(), b.as_bigint()) {
            if let Ok(other) = JsBigInt::parse_str(&self.format_value(a)) {
                return &other == self.heap.bigints.get(bi.0);
            }
            return false;
        }
        if a.is_number() && b.is_string() {
            return a.as_number().unwrap() == to_number_strict(self, b);
        }
        if a.is_string() && b.is_number() {
            return to_number_strict(self, a) == b.as_number().unwrap();
        }
        if a.is_bool() || b.is_bool() {
            return to_number_strict(self, a) == to_number_strict(self, b);
        }
        a.raw_bits() == b.raw_bits()
    }

    fn compare_lt(&self, a: JsValue, b: JsValue) -> bool {
        if let (Some(ax), Some(by)) = (a.as_bigint(), b.as_bigint()) {
            return self
                .heap
                .bigints
                .get(ax.0)
                .cmp_bigint(self.heap.bigints.get(by.0))
                == std::cmp::Ordering::Less;
        }
        if let (Some(bi), Some(n)) = (a.as_bigint(), b.as_number()) {
            return self.heap.bigints.get(bi.0).cmp_f64(n) == Some(std::cmp::Ordering::Less);
        }
        if let (Some(n), Some(bi)) = (a.as_number(), b.as_bigint()) {
            return self.heap.bigints.get(bi.0).cmp_f64(n) == Some(std::cmp::Ordering::Greater);
        }
        if a.is_string() && b.is_string() {
            return self.format_value(a) < self.format_value(b);
        }
        if let (Some(x), Some(y)) = (a.as_int32(), b.as_int32()) {
            return x < y;
        }
        to_number_strict(self, a) < to_number_strict(self, b)
    }

    fn compare_le(&self, a: JsValue, b: JsValue) -> bool {
        if let (Some(ax), Some(by)) = (a.as_bigint(), b.as_bigint()) {
            return self
                .heap
                .bigints
                .get(ax.0)
                .cmp_bigint(self.heap.bigints.get(by.0))
                != std::cmp::Ordering::Greater;
        }
        if let (Some(bi), Some(n)) = (a.as_bigint(), b.as_number()) {
            return matches!(
                self.heap.bigints.get(bi.0).cmp_f64(n),
                Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
            );
        }
        if let (Some(n), Some(bi)) = (a.as_number(), b.as_bigint()) {
            return matches!(
                self.heap.bigints.get(bi.0).cmp_f64(n),
                Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)
            );
        }
        if a.is_string() && b.is_string() {
            return self.format_value(a) <= self.format_value(b);
        }
        if let (Some(x), Some(y)) = (a.as_int32(), b.as_int32()) {
            return x <= y;
        }
        to_number_strict(self, a) <= to_number_strict(self, b)
    }

    fn canonical_numeric_index_string(key: &str) -> Option<f64> {
        if key == "-0" {
            return Some(-0.0);
        }
        let parsed = match key {
            "NaN" => f64::NAN,
            "Infinity" => f64::INFINITY,
            "-Infinity" => f64::NEG_INFINITY,
            _ => key.parse::<f64>().ok()?,
        };
        let formatted = if parsed.is_nan() {
            "NaN".to_string()
        } else if parsed.is_infinite() {
            if parsed.is_sign_positive() {
                "Infinity".to_string()
            } else {
                "-Infinity".to_string()
            }
        } else if parsed == 0.0 {
            "0".to_string()
        } else {
            format!("{parsed}")
        };
        if formatted == key {
            Some(parsed)
        } else {
            None
        }
    }

    fn as_array_index(&self, key_val: JsValue) -> Option<isize> {
        if let Some(i) = key_val.as_int32() {
            return Some(i as isize);
        }
        if let Some(f) = key_val.as_f64() {
            if f.is_finite() && f.fract() == 0.0 && f >= isize::MIN as f64 && f <= isize::MAX as f64
            {
                return Some(f as isize);
            }
            return None;
        }
        if key_val.is_string() {
            let s = self.format_value(key_val);
            if let Ok(i) = s.parse::<isize>() {
                if i.to_string() == s {
                    return Some(i);
                }
            }
        }
        None
    }

    /// Returns a human-readable display/error string. String values are
    /// converted lossily for lone surrogates; JS-semantic string operations
    /// should use exact UTF-16 helpers instead.
    pub fn format_value(&self, v: JsValue) -> String {
        if v.is_undefined() {
            "undefined".into()
        } else if v.is_null() {
            "null".into()
        } else if let Some(b) = v.as_bool() {
            if b {
                "true".into()
            } else {
                "false".into()
            }
        } else if let Some(i) = v.as_int32() {
            i.to_string()
        } else if let Some(f) = v.as_f64() {
            if f.is_nan() {
                "NaN".into()
            } else if f.is_infinite() {
                if f.is_sign_positive() {
                    "Infinity".into()
                } else {
                    "-Infinity".into()
                }
            } else if f == 0.0 {
                "0".into()
            } else {
                format!("{f}")
            }
        } else if let Some((buf, len)) = v.as_inline_ascii_bytes() {
            std::str::from_utf8(&buf[..len]).unwrap_or("").to_string()
        } else if let Some(atom) = v.as_atom_str() {
            self.atoms.get(atom).to_string()
        } else if let Some(sid) = v.as_heap_str() {
            self.heap.strings.get(sid.0).to_utf8_string()
        } else if let Some(obj_id) = v.as_object() {
            if let Some(s) = self.string_wrapper_value(obj_id) {
                return self.format_value(s);
            }
            if let Some(prim) = self.primitive_wrapper_value(obj_id) {
                return self.format_value(prim);
            }
            let rec = self.heap.objects.get(obj_id.0);
            if rec.exotic != ObjectRecord::NO_EXOTIC {
                match self.heap.exotics.get(rec.exotic) {
                    ExoticData::Error { name } => {
                        let msg = self.heap.get_property(obj_id, AtomId::MESSAGE);
                        let msg_s = if msg.is_undefined() {
                            String::new()
                        } else {
                            self.format_value(msg)
                        };
                        let n = self.atoms.get(*name);
                        if msg_s.is_empty() {
                            return n.to_string();
                        }
                        return format!("{n}: {msg_s}");
                    }
                    ExoticData::Date(ms) => {
                        return crate::builtins::date::format_date_string(*ms);
                    }
                    ExoticData::Promise(_) => return "[object Promise]".into(),
                    ExoticData::AsyncFromSyncIterator { .. } => return "[object Object]".into(),
                    ExoticData::Generator(gen) => {
                        return if gen.is_async {
                            "[object AsyncGenerator]".into()
                        } else {
                            "[object Generator]".into()
                        };
                    }
                    ExoticData::RegExp(re) => return format!("/{}/{}", re.pattern, re.flags),
                    ExoticData::Map(_) => return "[object Map]".into(),
                    ExoticData::Set(_) => return "[object Set]".into(),
                    ExoticData::WeakMap(_) => return "[object WeakMap]".into(),
                    ExoticData::WeakSet(_) => return "[object WeakSet]".into(),
                    ExoticData::WeakRef(_) => return "[object WeakRef]".into(),
                    ExoticData::FinalizationRegistry(_) => {
                        return "[object FinalizationRegistry]".into()
                    }
                    ExoticData::Proxy { .. } => return "[object Object]".into(),
                    ExoticData::HtmlDda => return "[object HTMLAllCollection]".into(),
                    ExoticData::ArrayBuffer(_) => return "[object ArrayBuffer]".into(),
                    ExoticData::SharedArrayBuffer(_) => return "[object SharedArrayBuffer]".into(),
                    ExoticData::DataView { .. } => return "[object DataView]".into(),
                    ExoticData::TypedArray(ta) => {
                        let ta_len = crate::builtins::typed_array::ta_effective_length(self, ta);
                        let mut parts = Vec::with_capacity(ta_len);
                        for i in 0..ta_len {
                            match ta.kind {
                                crate::builtins::typed_array::TypedArrayKind::BigInt64 => {
                                    let buf = self.heap.buffers.get(ta.buffer_id.0);
                                    let p = ta.byte_offset + i * 8;
                                    let v = i64::from_le_bytes([
                                        buf[p],
                                        buf[p + 1],
                                        buf[p + 2],
                                        buf[p + 3],
                                        buf[p + 4],
                                        buf[p + 5],
                                        buf[p + 6],
                                        buf[p + 7],
                                    ]);
                                    parts.push(v.to_string());
                                }
                                crate::builtins::typed_array::TypedArrayKind::BigUint64 => {
                                    let buf = self.heap.buffers.get(ta.buffer_id.0);
                                    let p = ta.byte_offset + i * 8;
                                    let v = u64::from_le_bytes([
                                        buf[p],
                                        buf[p + 1],
                                        buf[p + 2],
                                        buf[p + 3],
                                        buf[p + 4],
                                        buf[p + 5],
                                        buf[p + 6],
                                        buf[p + 7],
                                    ]);
                                    parts.push(v.to_string());
                                }
                                _ => {
                                    let el =
                                        crate::builtins::typed_array::read_ta_elem(self, *ta, i);
                                    parts.push(self.format_value(el));
                                }
                            }
                        }
                        return parts.join(",");
                    }
                }
            }
            "[object Object]".into()
        } else if let Some(arr_id) = v.as_array() {
            let arr = self.heap.arrays.get(arr_id.0);
            let mut parts = Vec::with_capacity(arr.elements.len());
            for &el in &arr.elements {
                if el.is_nullish() {
                    parts.push(String::new());
                } else {
                    parts.push(self.format_value(el));
                }
            }
            parts.join(",")
        } else if v.is_function() {
            "[Function]".into()
        } else if let Some(h) = v.as_host_object() {
            let guard = self.heap.host_objects.get(h.0).borrow();
            if guard.is_callable() {
                "[Function]".into()
            } else {
                format!("[object {}]", guard.type_name())
            }
        } else if let Some(bi) = v.as_bigint() {
            self.heap
                .bigints
                .get(bi.0)
                .to_string_radix(10)
                .unwrap_or_else(|_| "0".into())
        } else if let Some(sym) = v.as_symbol() {
            let desc = self
                .heap
                .symbol_entry(sym)
                .and_then(|s| s.description)
                .map(|a| self.atoms.get(a))
                .unwrap_or("");
            format!("Symbol({desc})")
        } else {
            "<accessor>".into()
        }
    }

    pub fn format_error(&self, err: &VmError) -> String {
        match err {
            VmError::Throw(v) => format!("Uncaught {}", self.format_value(*v)),
            _ => err.to_string(),
        }
    }
}

struct TempRootSink<'a>(&'a mut Vec<JsValue>);

impl TraceSink for TempRootSink<'_> {
    #[inline]
    fn mark_value(&mut self, value: JsValue) {
        self.0.push(value);
    }
    #[inline]
    fn mark_object(&mut self, id: ObjectId) {
        self.0.push(JsValue::from_object(id));
    }
    #[inline]
    fn mark_array(&mut self, id: ArrayId) {
        self.0.push(JsValue::from_array(id));
    }
    #[inline]
    fn mark_function(&mut self, id: FunctionId) {
        self.0.push(JsValue::from_function(id));
    }
    #[inline]
    fn mark_native_fn(&mut self, id: NativeFnId) {
        self.0.push(JsValue::from_native_fn(id));
    }
    #[inline]
    fn mark_symbol(&mut self, id: SymbolId) {
        self.0.push(JsValue::from_symbol(id));
    }
    #[inline]
    fn mark_upvalue(&mut self, _id: UpvalueId) {}
    #[inline]
    fn mark_string(&mut self, id: StringId) {
        self.0.push(JsValue::from_heap_str(id));
    }
    #[inline]
    fn mark_host_object(&mut self, id: HostObjectId) {
        self.0.push(JsValue::from_host_object(id));
    }
    #[inline]
    fn mark_accessor(&mut self, id: AccessorId) {
        self.0.push(JsValue::from_accessor(id));
    }
    #[inline]
    fn mark_exotic(&mut self, _id: ExoticId) {}
    #[inline]
    fn mark_async_frame(&mut self, _id: AsyncFrameId) {}
    #[inline]
    fn mark_buffer(&mut self, _id: BufferId) {}
    #[inline]
    fn mark_bigint(&mut self, id: BigIntId) {
        self.0.push(JsValue::from_bigint(id));
    }
}

#[inline]
fn to_int32(rt: &Runtime, v: JsValue) -> i32 {
    let n = to_number_strict(rt, v);
    if !n.is_finite() || n == 0.0 {
        return 0;
    }
    let wrapped = n.trunc().rem_euclid(4_294_967_296.0);
    wrapped as u32 as i32
}

#[inline]
fn numeric_sub(rt: &Runtime, lhs: JsValue, rhs: JsValue) -> JsValue {
    if let (Some(x), Some(y)) = (lhs.as_int32(), rhs.as_int32()) {
        let diff = (x as i64) - (y as i64);
        if let Ok(i) = i32::try_from(diff) {
            return JsValue::from_int32(i);
        }
        return JsValue::from_f64(diff as f64);
    }
    JsValue::from_number(to_number_strict(rt, lhs) - to_number_strict(rt, rhs))
}

#[inline]
fn numeric_mul(rt: &Runtime, lhs: JsValue, rhs: JsValue) -> JsValue {
    if let (Some(x), Some(y)) = (lhs.as_int32(), rhs.as_int32()) {
        let prod = (x as i64) * (y as i64);
        if let Ok(i) = i32::try_from(prod) {
            if i == 0 && (x < 0 || y < 0) {
                return JsValue::from_f64(-0.0);
            }
            return JsValue::from_int32(i);
        }
        return JsValue::from_f64(prod as f64);
    }
    JsValue::from_number(to_number_strict(rt, lhs) * to_number_strict(rt, rhs))
}

fn native_import_meta_resolve(
    rt: &mut Runtime,
    realm: RealmId,
    this_val: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let spec_units = match args.first() {
        Some(&v) => rt.value_to_js_string_units(realm, v)?,
        None => Vec::new(),
    };
    let referrer_units = this_val
        .as_object()
        .map(|obj| {
            let url_atom = rt.atoms.intern("url");
            let v = rt.heap.get_property(obj, url_atom);
            if v.is_string() {
                crate::string::js_string_utf16(rt, v).unwrap_or_default()
            } else {
                Vec::new()
            }
        })
        .unwrap_or_default();
    if let Some(resolved) = rt.hooks.resolve_module_utf16(&referrer_units, &spec_units) {
        return Ok(rt.alloc_string_value(&resolved));
    }
    Ok(crate::string::alloc_js_string_utf16(rt, &spec_units))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedder::BufferHostHooks;

    #[test]
    fn format_error_formats_thrown_values_and_other_variants() {
        let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
        let realm = rt.default_realm();

        let err = rt
            .eval_script(realm, "throw new Error('boom')", false)
            .expect_err("expected thrown error");
        assert_eq!(rt.format_error(&err), "Uncaught Error: boom");

        let err = rt
            .eval_script(realm, "throw 'plain'", false)
            .expect_err("expected thrown string");
        assert_eq!(rt.format_error(&err), "Uncaught plain");

        assert_eq!(
            rt.format_error(&VmError::TypeError("bad".into())),
            "TypeError: bad"
        );
        assert_eq!(
            rt.format_error(&VmError::Interrupted),
            "Error: execution interrupted"
        );
    }
}
