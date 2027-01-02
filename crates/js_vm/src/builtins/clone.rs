use std::collections::HashMap;

use js_common::AtomId;

use crate::arena::{BufferId, ObjectId, RealmId};
use crate::builtins::collections::{MapRecord, SetRecord};
use crate::builtins::error::make_error;
use crate::builtins::regexp::alloc_regexp;
use crate::builtins::typed_array::{alloc_buffer_obj, wrap_ta, TypedArrayRecord};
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
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "queueMicrotask callback must be a function".into(),
        ));
    }
    rt.enqueue_microtask(cb);
    Ok(JsValue::UNDEFINED)
}

fn global_structured_clone(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let root_start = rt.roots.len();
    rt.push_root(val);
    let mut memo = HashMap::new();
    let res = clone_value(rt, realm, val, &mut memo);
    rt.pop_roots(root_start);
    res
}

fn clone_buffer_obj(
    rt: &mut Runtime,
    realm: RealmId,
    orig_buf_obj: ObjectId,
    memo: &mut HashMap<u64, JsValue>,
) -> Result<(ObjectId, BufferId), VmError> {
    let orig_val = JsValue::from_object(orig_buf_obj);
    let cloned_val = clone_value(rt, realm, orig_val, memo)?;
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

fn clone_value(
    rt: &mut Runtime,
    realm: RealmId,
    val: JsValue,
    memo: &mut HashMap<u64, JsValue>,
) -> Result<JsValue, VmError> {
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
        return Err(VmError::TypeError("Value cannot be cloned".into()));
    }

    let bits = val.raw_bits();
    if let Some(&existing) = memo.get(&bits) {
        return Ok(existing);
    }

    if let Some(arr_id) = val.as_array() {
        let len = rt.heap.arrays.get(arr_id.0).elements.len();
        let new_arr = rt.heap.alloc_array(Vec::with_capacity(len));
        let new_val = JsValue::from_array(new_arr);
        rt.push_root(new_val);
        memo.insert(bits, new_val);

        let orig_elems = rt.heap.arrays.get(arr_id.0).elements.clone();
        let mut cloned_elems = Vec::with_capacity(orig_elems.len());
        for el in orig_elems {
            let cel = clone_value(rt, realm, el, memo)?;
            rt.push_root(cel);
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
                let cpv = clone_value(rt, realm, pv, memo)?;
                let backing = rt.heap.ensure_array_backing_object(new_arr);
                rt.heap.set_own_property(backing, a, cpv);
            }
        }
        return Ok(new_val);
    }

    if let Some(obj_id) = val.as_object() {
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
                    memo.insert(bits, new_val);
                    return Ok(new_val);
                }
                ExoticData::RegExp(re) => {
                    let new_obj = alloc_regexp(rt, realm, &re.pattern, &re.flags)?;
                    let new_val = JsValue::from_object(new_obj);
                    rt.push_root(new_val);
                    memo.insert(bits, new_val);
                    return Ok(new_val);
                }
                ExoticData::ArrayBuffer(buf_id) => {
                    let bytes = rt.heap.buffers.get(buf_id.0).clone();
                    let (new_obj, new_buf_id) = alloc_buffer_obj(rt, realm, bytes.len());
                    rt.heap
                        .buffers
                        .get_mut(new_buf_id.0)
                        .copy_from_slice(&bytes);
                    let new_val = JsValue::from_object(new_obj);
                    rt.push_root(new_val);
                    memo.insert(bits, new_val);
                    return Ok(new_val);
                }
                ExoticData::TypedArray(ta) => {
                    let (new_buf_obj, new_buf_id) =
                        clone_buffer_obj(rt, realm, ta.buffer_obj, memo)?;
                    let new_obj = wrap_ta(
                        rt,
                        realm,
                        TypedArrayRecord {
                            kind: ta.kind,
                            buffer_obj: new_buf_obj,
                            buffer_id: new_buf_id,
                            byte_offset: ta.byte_offset,
                            length: ta.length,
                        },
                    );
                    let new_val = JsValue::from_object(new_obj);
                    rt.push_root(new_val);
                    memo.insert(bits, new_val);
                    return Ok(new_val);
                }
                ExoticData::DataView {
                    buffer_obj,
                    byte_offset,
                    byte_length,
                    ..
                } => {
                    let (new_buf_obj, new_buf_id) = clone_buffer_obj(rt, realm, buffer_obj, memo)?;
                    let proto = rt.realms[realm.0 as usize].data_view_proto;
                    let new_obj = rt.heap.alloc_object_with_exotic(
                        Some(proto),
                        ExoticData::DataView {
                            buffer_obj: new_buf_obj,
                            buffer_id: new_buf_id,
                            byte_offset,
                            byte_length,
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
                        JsValue::from_int32(byte_offset as i32),
                        PropertyFlags::NON_ENUM_CONST,
                    );
                    rt.heap.set_own_property_with_flags(
                        new_obj,
                        AtomId::BYTE_LENGTH.into(),
                        JsValue::from_int32(byte_length as i32),
                        PropertyFlags::NON_ENUM_CONST,
                    );
                    memo.insert(bits, new_val);
                    return Ok(new_val);
                }
                ExoticData::Map(m) => {
                    let proto = rt.realms[realm.0 as usize].map_proto;
                    let new_obj = rt.heap.alloc_object_with_exotic(
                        Some(proto),
                        ExoticData::Map(MapRecord::default()),
                    );
                    let new_val = JsValue::from_object(new_obj);
                    rt.push_root(new_val);
                    memo.insert(bits, new_val);
                    let new_ex = rt.heap.objects.get(new_obj.0).exotic;
                    for (k, v) in m.entries {
                        let ck = clone_value(rt, realm, k, memo)?;
                        rt.push_root(ck);
                        let cv = clone_value(rt, realm, v, memo)?;
                        rt.push_root(cv);
                        if let ExoticData::Map(nm) = rt.heap.exotics.get_mut(new_ex) {
                            nm.entries.push((ck, cv));
                        }
                    }
                    return Ok(new_val);
                }
                ExoticData::Set(s) => {
                    let proto = rt.realms[realm.0 as usize].set_proto;
                    let new_obj = rt.heap.alloc_object_with_exotic(
                        Some(proto),
                        ExoticData::Set(SetRecord::default()),
                    );
                    let new_val = JsValue::from_object(new_obj);
                    rt.push_root(new_val);
                    memo.insert(bits, new_val);
                    let new_ex = rt.heap.objects.get(new_obj.0).exotic;
                    for v in s.values {
                        let cv = clone_value(rt, realm, v, memo)?;
                        rt.push_root(cv);
                        if let ExoticData::Set(ns) = rt.heap.exotics.get_mut(new_ex) {
                            ns.values.push(cv);
                        }
                    }
                    return Ok(new_val);
                }
                ExoticData::Error { name } => {
                    let msg_val = rt.heap.get_property(obj_id, AtomId::MESSAGE);
                    let msg = if msg_val.is_undefined() {
                        String::new()
                    } else {
                        rt.format_value(msg_val)
                    };
                    let new_val = make_error(rt, realm, name, &msg);
                    rt.push_root(new_val);
                    memo.insert(bits, new_val);
                    return Ok(new_val);
                }
                ExoticData::Promise(_)
                | ExoticData::Generator(_)
                | ExoticData::WeakMap(_)
                | ExoticData::WeakSet(_)
                | ExoticData::WeakRef(_)
                | ExoticData::Proxy { .. }
                | ExoticData::HtmlDda => {
                    return Err(VmError::TypeError("Object cannot be cloned".into()));
                }
            }
        }

        // Plain object
        let proto = rt.realms[realm.0 as usize].object_proto;
        let new_obj = rt.heap.alloc_object(Some(proto));
        let new_val = JsValue::from_object(new_obj);
        rt.push_root(new_val);
        memo.insert(bits, new_val);

        let atoms = rt.heap.own_enumerable_atoms(obj_id);
        for a in atoms {
            if rt.atoms.get(a).starts_with('\0') {
                continue;
            }
            let pv = rt.get_object_prop_with_getter(realm, obj_id, a.into())?;
            let cpv = clone_value(rt, realm, pv, memo)?;
            rt.heap.set_own_property(new_obj, a, cpv);
        }
        return Ok(new_val);
    }

    Err(VmError::TypeError("Value cannot be cloned".into()))
}
