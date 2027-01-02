use std::collections::{HashMap, HashSet};

use js_common::AtomId;

use crate::arena::{BufferId, ObjectId, RealmId};
use crate::builtins::collections::{MapRecord, SetRecord};
use crate::builtins::regexp::alloc_regexp;
use crate::builtins::typed_array::{wrap_ta, TypedArrayRecord};
use crate::embedder::VmError;
use crate::heap::{ExoticData, ObjectRecord};
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

pub fn install(rt: &mut Runtime, realm: RealmId) {
    rt.define_global_fn(realm, "queueMicrotask", global_queue_microtask);
    rt.define_global_fn(realm, "structuredClone", global_structured_clone);
}

fn global_queue_microtask(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !rt.is_callable_value(cb) {
        return Err(VmError::TypeError(
            "queueMicrotask callback must be a function".into(),
        ));
    }
    rt.enqueue_microtask(realm, cb);
    Ok(JsValue::UNDEFINED)
}

#[derive(Clone, Debug)]
enum ViewInfo {
    TypedArray(TypedArrayRecord),
    DataView {
        byte_offset: usize,
        byte_length: usize,
    },
}

const MAX_CLONE_DEPTH: usize = 128;

struct CloneContext {
    memo: HashMap<u64, JsValue>,
    transfers: HashMap<u32, JsValue>,
    view_info: HashMap<u32, ViewInfo>,
    work: usize,
}

fn data_clone_error(msg: &str) -> VmError {
    VmError::TypeError(format!("DataCloneError: {msg}"))
}

fn global_structured_clone(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let options = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let root_start = rt.roots.len();
    rt.push_root(val);
    rt.push_root(options);

    let mut ctx = CloneContext {
        memo: HashMap::new(),
        transfers: HashMap::new(),
        view_info: HashMap::new(),
        work: 0,
    };

    let result = (|| -> Result<JsValue, VmError> {
        let mut transfer_entries: Vec<(ObjectId, BufferId)> = Vec::new();
        if !options.is_undefined() && !options.is_null() {
            let Some(opts_obj) = options.as_object() else {
                return Err(VmError::TypeError(
                    "structuredClone options must be an object".into(),
                ));
            };
            let transfer_atom = rt.intern("transfer");
            let transfer_val =
                rt.get_object_prop_with_getter(realm, opts_obj, transfer_atom.into())?;
            rt.push_root(transfer_val);
            if !transfer_val.is_undefined() && !transfer_val.is_null() {
                let Some(transfer_arr) = transfer_val.as_array() else {
                    return Err(VmError::TypeError(
                        "structuredClone transfer option must be an array".into(),
                    ));
                };
                let entries = rt.heap.arrays.get(transfer_arr.0).elements.clone();
                let mut seen = HashSet::new();
                for entry in entries {
                    let Some(orig_id) = entry.as_object() else {
                        return Err(data_clone_error(
                            "transfer list contains a non-transferable value",
                        ));
                    };
                    let ex = rt.heap.objects.get(orig_id.0).exotic;
                    if ex == ObjectRecord::NO_EXOTIC {
                        return Err(data_clone_error(
                            "transfer list contains a non-transferable value",
                        ));
                    }
                    let buf_id = match rt.heap.exotics.get(ex) {
                        ExoticData::ArrayBuffer(b) => *b,
                        _ => {
                            return Err(data_clone_error(
                                "transfer list contains a non-transferable value",
                            ));
                        }
                    };
                    if !seen.insert(orig_id.0) {
                        return Err(data_clone_error(
                            "transfer list contains a duplicate ArrayBuffer",
                        ));
                    }
                    rt.push_root(entry);
                    transfer_entries.push((orig_id, buf_id));
                }
            }
        }

        // Detach all views that reference buffers being transferred before any
        // allocation can observe a half-transferred state.
        if !transfer_entries.is_empty() {
            let overhead = transfer_entries.len().saturating_mul(160);
            rt.ensure_heap_bytes(overhead)?;
        }
        let transfer_buf_ids: HashSet<u32> = transfer_entries.iter().map(|&(_, b)| b.0).collect();
        if !transfer_buf_ids.is_empty() {
            detach_views_for_buffers(rt, &transfer_buf_ids, &mut ctx)?;
        }

        for &(orig_id, buf_id) in &transfer_entries {
            let bytes = std::mem::take(rt.heap.buffers.get_mut(buf_id.0));
            let new_val = rt.alloc_array_buffer(realm, bytes);
            rt.push_root(new_val);
            let orig_val = JsValue::from_object(orig_id);
            ctx.memo.insert(orig_val.raw_bits(), new_val);
            ctx.transfers.insert(orig_id.0, new_val);
            rt.heap.set_own_property_with_flags(
                orig_id,
                AtomId::BYTE_LENGTH.into(),
                JsValue::from_int32(0),
                PropertyFlags::NON_ENUM_CONST,
            );
        }

        clone_value(rt, realm, val, &mut ctx, 0)
    })();

    rt.pop_roots(root_start);
    result
}

fn detach_views_for_buffers(
    rt: &mut Runtime,
    transfer_buf_ids: &HashSet<u32>,
    ctx: &mut CloneContext,
) -> Result<(), VmError> {
    let object_ids: Vec<u32> = rt.heap.objects.iter_live_ids().collect();
    let mut work = 0usize;
    for id in object_ids {
        rt.work_step(&mut work)?;
        let obj_id = ObjectId(id);
        let ex = rt.heap.objects.get(id).exotic;
        if ex == ObjectRecord::NO_EXOTIC {
            continue;
        }
        match rt.heap.exotics.get(ex).clone() {
            ExoticData::TypedArray(rec) if transfer_buf_ids.contains(&rec.buffer_id.0) => {
                ctx.view_info.insert(id, ViewInfo::TypedArray(rec));
                if let ExoticData::TypedArray(cur) = rt.heap.exotics.get_mut(ex) {
                    cur.length = 0;
                    cur.byte_offset = 0;
                }
                rt.heap.set_own_property_with_flags(
                    obj_id,
                    AtomId::LENGTH.into(),
                    JsValue::from_int32(0),
                    PropertyFlags::NON_ENUM_CONST,
                );
                rt.heap.set_own_property_with_flags(
                    obj_id,
                    AtomId::BYTE_LENGTH.into(),
                    JsValue::from_int32(0),
                    PropertyFlags::NON_ENUM_CONST,
                );
                rt.heap.set_own_property_with_flags(
                    obj_id,
                    AtomId::BYTE_OFFSET.into(),
                    JsValue::from_int32(0),
                    PropertyFlags::NON_ENUM_CONST,
                );
            }
            ExoticData::DataView {
                buffer_id,
                byte_offset,
                byte_length,
                ..
            } if transfer_buf_ids.contains(&buffer_id.0) => {
                ctx.view_info.insert(
                    id,
                    ViewInfo::DataView {
                        byte_offset,
                        byte_length,
                    },
                );
                if let ExoticData::DataView {
                    byte_offset: off,
                    byte_length: len,
                    ..
                } = rt.heap.exotics.get_mut(ex)
                {
                    *off = 0;
                    *len = 0;
                }
                rt.heap.set_own_property_with_flags(
                    obj_id,
                    AtomId::BYTE_LENGTH.into(),
                    JsValue::from_int32(0),
                    PropertyFlags::NON_ENUM_CONST,
                );
                rt.heap.set_own_property_with_flags(
                    obj_id,
                    AtomId::BYTE_OFFSET.into(),
                    JsValue::from_int32(0),
                    PropertyFlags::NON_ENUM_CONST,
                );
            }
            _ => {}
        }
    }
    Ok(())
}

fn clone_buffer_obj(
    rt: &mut Runtime,
    realm: RealmId,
    orig_buf_obj: ObjectId,
    ctx: &mut CloneContext,
    depth: usize,
) -> Result<(ObjectId, BufferId), VmError> {
    let orig_val = JsValue::from_object(orig_buf_obj);
    let cloned_val = clone_value(rt, realm, orig_val, ctx, depth)?;
    let new_obj = cloned_val
        .as_object()
        .ok_or_else(|| VmError::TypeError("Failed to clone ArrayBuffer".into()))?;
    let ex = rt.heap.objects.get(new_obj.0).exotic;
    let buf_id = match rt.heap.exotics.get(ex) {
        ExoticData::ArrayBuffer(bid) => *bid,
        _ => return Err(VmError::TypeError("Failed to clone ArrayBuffer".into())),
    };
    Ok((new_obj, buf_id))
}

fn error_proto_for_kind(rt: &Runtime, realm: RealmId, kind: AtomId) -> ObjectId {
    let r = &rt.realms[realm.0 as usize];
    if kind == AtomId::TYPE_ERROR {
        r.type_error_proto
    } else if kind == AtomId::REFERENCE_ERROR {
        r.reference_error_proto
    } else if kind == AtomId::SYNTAX_ERROR {
        r.syntax_error_proto
    } else if kind == AtomId::RANGE_ERROR {
        r.range_error_proto
    } else if kind == AtomId::URI_ERROR {
        r.uri_error_proto
    } else if kind == AtomId::EVAL_ERROR {
        r.eval_error_proto
    } else if rt.atoms.get(kind) == "AggregateError" {
        r.aggregate_error_proto
    } else {
        r.error_proto
    }
}

fn clone_error(
    rt: &mut Runtime,
    realm: RealmId,
    obj_id: ObjectId,
    kind: AtomId,
    bits: u64,
    ctx: &mut CloneContext,
    depth: usize,
) -> Result<JsValue, VmError> {
    let proto = error_proto_for_kind(rt, realm, kind);
    let new_obj = rt
        .heap
        .alloc_object_with_exotic(Some(proto), ExoticData::Error { name: kind });
    let new_val = JsValue::from_object(new_obj);
    rt.push_root(new_val);
    ctx.memo.insert(bits, new_val);

    for atom in [AtomId::NAME, AtomId::MESSAGE, AtomId::STACK] {
        if rt.heap.has_property(obj_id, atom.into()) {
            let orig = rt.get_object_prop_with_getter(realm, obj_id, atom.into())?;
            rt.push_root(orig);
            let cloned = clone_value(rt, realm, orig, ctx, depth + 1)?;
            rt.push_root(cloned);
            rt.heap.set_own_property_with_flags(
                new_obj,
                atom.into(),
                cloned,
                PropertyFlags::BUILTIN_METHOD,
            );
        }
    }

    let cause_atom = AtomId::CAUSE;
    if rt
        .heap
        .lookup_own_property_entry(obj_id, cause_atom.into())
        .is_some()
    {
        let orig = rt.get_object_prop_with_getter(realm, obj_id, cause_atom.into())?;
        rt.push_root(orig);
        let cloned = clone_value(rt, realm, orig, ctx, depth + 1)?;
        rt.push_root(cloned);
        rt.heap.set_own_property_with_flags(
            new_obj,
            cause_atom.into(),
            cloned,
            PropertyFlags::BUILTIN_METHOD,
        );
    }

    let errors_atom = rt.intern("errors");
    if rt.atoms.get(kind) == "AggregateError"
        && rt
            .heap
            .lookup_own_property_entry(obj_id, errors_atom.into())
            .is_some()
    {
        let orig = rt.get_object_prop_with_getter(realm, obj_id, errors_atom.into())?;
        rt.push_root(orig);
        let cloned = clone_value(rt, realm, orig, ctx, depth + 1)?;
        rt.push_root(cloned);
        rt.heap.set_own_property_with_flags(
            new_obj,
            errors_atom.into(),
            cloned,
            PropertyFlags::BUILTIN_METHOD,
        );
    }

    let atoms = rt.heap.own_enumerable_atoms(obj_id);
    for a in atoms {
        if rt.atoms.get(a).starts_with('\0') {
            continue;
        }
        if a == AtomId::NAME
            || a == AtomId::MESSAGE
            || a == AtomId::STACK
            || a == cause_atom
            || a == errors_atom
        {
            continue;
        }
        let orig = rt.get_object_prop_with_getter(realm, obj_id, a.into())?;
        rt.push_root(orig);
        let cloned = clone_value(rt, realm, orig, ctx, depth + 1)?;
        rt.push_root(cloned);
        rt.heap.set_own_property(new_obj, a, cloned);
    }
    Ok(new_val)
}

fn clone_value(
    rt: &mut Runtime,
    realm: RealmId,
    val: JsValue,
    ctx: &mut CloneContext,
    depth: usize,
) -> Result<JsValue, VmError> {
    if depth > MAX_CLONE_DEPTH {
        return Err(VmError::RangeError(
            "structuredClone depth limit exceeded".into(),
        ));
    }
    rt.alloc_work_step(&mut ctx.work)?;
    if val.is_undefined()
        || val.is_null()
        || val.is_bool()
        || val.is_number()
        || val.is_string()
        || val.is_bigint()
    {
        return Ok(val);
    }
    if val.is_function() || val.is_symbol() || val.is_host_object() {
        return Err(data_clone_error("Value cannot be cloned"));
    }

    rt.push_root(val);
    let bits = val.raw_bits();
    if let Some(&existing) = ctx.memo.get(&bits) {
        return Ok(existing);
    }

    if let Some(arr_id) = val.as_array() {
        let len = rt.heap.arrays.get(arr_id.0).elements.len();
        let bytes = len
            .checked_mul(std::mem::size_of::<JsValue>())
            .ok_or_else(|| VmError::RangeError("Invalid array length".into()))?;
        if bytes > crate::vm::MAX_SINGLE_ALLOC_BYTES {
            return Err(VmError::RangeError("Invalid array length".into()));
        }
        rt.ensure_heap_bytes(bytes)?;
        let new_arr = rt.heap.alloc_array(Vec::new());
        let new_val = JsValue::from_array(new_arr);
        rt.push_root(new_val);
        ctx.memo.insert(bits, new_val);

        let orig_elems = rt.heap.arrays.get(arr_id.0).elements.clone();
        let mut cloned_elems = Vec::new();
        if cloned_elems.try_reserve_exact(orig_elems.len()).is_err() {
            return Err(VmError::OutOfMemory);
        }
        for el in orig_elems {
            let cel = clone_value(rt, realm, el, ctx, depth + 1)?;
            rt.push_root(cel);
            rt.heap.write_barrier(cel);
            cloned_elems.push(cel);
        }
        rt.heap.arrays.get_mut(new_arr.0).elements = cloned_elems;

        if let Some(props_obj) = rt.heap.arrays.get(arr_id.0).props {
            let atoms = rt.heap.own_enumerable_atoms(props_obj);
            for a in atoms {
                if rt.atoms.get(a).starts_with('\0') {
                    continue;
                }
                let pv = rt.get_object_prop_with_getter(realm, props_obj, a.into())?;
                rt.push_root(pv);
                let cpv = clone_value(rt, realm, pv, ctx, depth + 1)?;
                rt.push_root(cpv);
                let backing = rt.heap.ensure_array_backing_object(new_arr);
                rt.heap.set_own_property(backing, a, cpv);
            }
        }
        return Ok(new_val);
    }

    if let Some(obj_id) = val.as_object() {
        if let Some(prim) = rt.primitive_wrapper_value(obj_id) {
            if prim.is_symbol() {
                return Err(data_clone_error("Symbol object could not be cloned"));
            }
            let new_val = if prim.is_number() {
                let proto = rt.realms[realm.0 as usize].number_proto;
                rt.alloc_primitive_wrapper(realm, proto, prim)
            } else if prim.is_bool() {
                let proto = rt.realms[realm.0 as usize].boolean_proto;
                rt.alloc_primitive_wrapper(realm, proto, prim)
            } else if prim.is_bigint() {
                let proto = rt.realms[realm.0 as usize].bigint_proto;
                rt.alloc_primitive_wrapper(realm, proto, prim)
            } else {
                return Err(data_clone_error("Object cannot be cloned"));
            };
            rt.push_root(new_val);
            ctx.memo.insert(bits, new_val);
            return Ok(new_val);
        }
        if let Some(s) = rt.string_wrapper_value(obj_id) {
            let new_val = rt.construct_string_wrapper(realm, &[s])?;
            rt.push_root(new_val);
            ctx.memo.insert(bits, new_val);
            return Ok(new_val);
        }
        let ex = rt.heap.objects.get(obj_id.0).exotic;
        if ex != ObjectRecord::NO_EXOTIC {
            let kind = rt.heap.exotics.get(ex).clone();
            match kind {
                ExoticData::Date(ms) => {
                    let proto = rt.realms[realm.0 as usize].date_proto;
                    let new_obj = rt
                        .heap
                        .alloc_object_with_exotic(Some(proto), ExoticData::Date(ms));
                    let new_val = JsValue::from_object(new_obj);
                    rt.push_root(new_val);
                    ctx.memo.insert(bits, new_val);
                    return Ok(new_val);
                }
                ExoticData::RegExp(re) => {
                    let new_obj = alloc_regexp(rt, realm, &re.pattern, &re.flags)?;
                    let new_val = JsValue::from_object(new_obj);
                    rt.push_root(new_val);
                    ctx.memo.insert(bits, new_val);
                    return Ok(new_val);
                }
                ExoticData::ArrayBuffer(buf_id) => {
                    let buf_len = rt.heap.buffers.get(buf_id.0).len();
                    rt.ensure_heap_bytes(buf_len.saturating_add(32))?;
                    let bytes = rt.heap.buffers.get(buf_id.0).clone();
                    rt.gc_safepoint()?;
                    let new_val = rt.alloc_array_buffer(realm, bytes);
                    rt.push_root(new_val);
                    ctx.memo.insert(bits, new_val);
                    return Ok(new_val);
                }
                ExoticData::TypedArray(ta) => {
                    let orig_rec = match ctx.view_info.get(&obj_id.0) {
                        Some(ViewInfo::TypedArray(rec)) => *rec,
                        _ => ta,
                    };
                    let (new_buf_obj, new_buf_id) =
                        clone_buffer_obj(rt, realm, orig_rec.buffer_obj, ctx, depth + 1)?;
                    let new_obj = wrap_ta(
                        rt,
                        realm,
                        TypedArrayRecord {
                            kind: orig_rec.kind,
                            buffer_obj: new_buf_obj,
                            buffer_id: new_buf_id,
                            byte_offset: orig_rec.byte_offset,
                            length: orig_rec.length,
                        },
                    );
                    let new_val = JsValue::from_object(new_obj);
                    rt.push_root(new_val);
                    ctx.memo.insert(bits, new_val);
                    return Ok(new_val);
                }
                ExoticData::DataView {
                    buffer_obj,
                    byte_offset,
                    byte_length,
                    ..
                } => {
                    let (orig_offset, orig_length) = match ctx.view_info.get(&obj_id.0) {
                        Some(ViewInfo::DataView {
                            byte_offset,
                            byte_length,
                        }) => (*byte_offset, *byte_length),
                        _ => (byte_offset, byte_length),
                    };
                    let (new_buf_obj, new_buf_id) =
                        clone_buffer_obj(rt, realm, buffer_obj, ctx, depth + 1)?;
                    let proto = rt.realms[realm.0 as usize].data_view_proto;
                    let new_obj = rt.heap.alloc_object_with_exotic(
                        Some(proto),
                        ExoticData::DataView {
                            buffer_obj: new_buf_obj,
                            buffer_id: new_buf_id,
                            byte_offset: orig_offset,
                            byte_length: orig_length,
                        },
                    );
                    let new_val = JsValue::from_object(new_obj);
                    rt.push_root(new_val);
                    rt.heap.set_own_property_with_flags(
                        new_obj,
                        AtomId::BUFFER.into(),
                        JsValue::from_object(new_buf_obj),
                        PropertyFlags::NON_ENUM_CONST,
                    );
                    rt.heap.set_own_property_with_flags(
                        new_obj,
                        AtomId::BYTE_OFFSET.into(),
                        JsValue::from_int32(orig_offset as i32),
                        PropertyFlags::NON_ENUM_CONST,
                    );
                    rt.heap.set_own_property_with_flags(
                        new_obj,
                        AtomId::BYTE_LENGTH.into(),
                        JsValue::from_int32(orig_length as i32),
                        PropertyFlags::NON_ENUM_CONST,
                    );
                    ctx.memo.insert(bits, new_val);
                    return Ok(new_val);
                }
                ExoticData::Map(m) => {
                    rt.ensure_heap_bytes(
                        m.entries
                            .len()
                            .saturating_mul(Runtime::MAP_ENTRY_HEAP_BYTES),
                    )?;
                    let proto = rt.realms[realm.0 as usize].map_proto;
                    let new_obj = rt.heap.alloc_object_with_exotic(
                        Some(proto),
                        ExoticData::Map(MapRecord::default()),
                    );
                    let new_val = JsValue::from_object(new_obj);
                    rt.push_root(new_val);
                    ctx.memo.insert(bits, new_val);
                    let new_ex = rt.heap.objects.get(new_obj.0).exotic;
                    for (k, v) in m.entries {
                        let ck = clone_value(rt, realm, k, ctx, depth + 1)?;
                        rt.push_root(ck);
                        let cv = clone_value(rt, realm, v, ctx, depth + 1)?;
                        rt.push_root(cv);
                        rt.heap.write_barrier(ck);
                        rt.heap.write_barrier(cv);
                        if let ExoticData::Map(nm) = rt.heap.exotics.get_mut(new_ex) {
                            nm.entries.push((ck, cv));
                        }
                    }
                    return Ok(new_val);
                }
                ExoticData::Set(s) => {
                    rt.ensure_heap_bytes(
                        s.values.len().saturating_mul(Runtime::SET_ENTRY_HEAP_BYTES),
                    )?;
                    let proto = rt.realms[realm.0 as usize].set_proto;
                    let new_obj = rt.heap.alloc_object_with_exotic(
                        Some(proto),
                        ExoticData::Set(SetRecord::default()),
                    );
                    let new_val = JsValue::from_object(new_obj);
                    rt.push_root(new_val);
                    ctx.memo.insert(bits, new_val);
                    let new_ex = rt.heap.objects.get(new_obj.0).exotic;
                    for v in s.values {
                        let cv = clone_value(rt, realm, v, ctx, depth + 1)?;
                        rt.push_root(cv);
                        rt.heap.write_barrier(cv);
                        if let ExoticData::Set(ns) = rt.heap.exotics.get_mut(new_ex) {
                            ns.values.push(cv);
                        }
                    }
                    return Ok(new_val);
                }
                ExoticData::Error { name } => {
                    return clone_error(rt, realm, obj_id, name, bits, ctx, depth);
                }
                ExoticData::Promise(_)
                | ExoticData::Generator(_)
                | ExoticData::AsyncFromSyncIterator { .. }
                | ExoticData::WeakMap(_)
                | ExoticData::WeakSet(_)
                | ExoticData::WeakRef(_)
                | ExoticData::Proxy { .. }
                | ExoticData::HtmlDda => {
                    return Err(data_clone_error("Object cannot be cloned"));
                }
            }
        }

        // Plain object
        let proto = rt.realms[realm.0 as usize].object_proto;
        let new_obj = rt.heap.alloc_object(Some(proto));
        let new_val = JsValue::from_object(new_obj);
        rt.push_root(new_val);
        ctx.memo.insert(bits, new_val);

        let atoms = rt.heap.own_enumerable_atoms(obj_id);
        for a in atoms {
            if rt.atoms.get(a).starts_with('\0') {
                continue;
            }
            let pv = rt.get_object_prop_with_getter(realm, obj_id, a.into())?;
            rt.push_root(pv);
            let cpv = clone_value(rt, realm, pv, ctx, depth + 1)?;
            rt.push_root(cpv);
            rt.heap.set_own_property(new_obj, a, cpv);
        }
        return Ok(new_val);
    }

    Err(data_clone_error("Value cannot be cloned"))
}
