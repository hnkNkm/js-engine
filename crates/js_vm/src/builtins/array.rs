use std::cmp::Ordering;

use js_common::AtomId;

use crate::arena::RealmId;
use crate::builtins::define_method;
use crate::embedder::VmError;
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let (obj_proto, arr_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (r.object_proto, r.array_proto)
    };

    define_method(rt, arr_proto, "push", proto_push);
    define_method(rt, arr_proto, "pop", proto_pop);
    define_method(rt, arr_proto, "shift", proto_shift);
    define_method(rt, arr_proto, "unshift", proto_unshift);
    define_method(rt, arr_proto, "slice", proto_slice);
    define_method(rt, arr_proto, "splice", proto_splice);
    define_method(rt, arr_proto, "concat", proto_concat);
    define_method(rt, arr_proto, "indexOf", proto_index_of);
    define_method(rt, arr_proto, "lastIndexOf", proto_last_index_of);
    define_method(rt, arr_proto, "includes", proto_includes);
    define_method(rt, arr_proto, "join", proto_join);
    define_method(rt, arr_proto, "reverse", proto_reverse);
    define_method(rt, arr_proto, "sort", proto_sort);
    define_method(rt, arr_proto, "fill", proto_fill);
    define_method(rt, arr_proto, "flat", proto_flat);
    define_method(rt, arr_proto, "flatMap", proto_flat_map);
    define_method(rt, arr_proto, "forEach", proto_for_each);
    define_method(rt, arr_proto, "map", proto_map);
    define_method(rt, arr_proto, "filter", proto_filter);
    define_method(rt, arr_proto, "reduce", proto_reduce);
    define_method(rt, arr_proto, "reduceRight", proto_reduce_right);
    define_method(rt, arr_proto, "find", proto_find);
    define_method(rt, arr_proto, "findIndex", proto_find_index);
    define_method(rt, arr_proto, "findLast", proto_find_last);
    define_method(rt, arr_proto, "findLastIndex", proto_find_last_index);
    define_method(rt, arr_proto, "toReversed", proto_to_reversed);
    define_method(rt, arr_proto, "toSorted", proto_to_sorted);
    define_method(rt, arr_proto, "toSpliced", proto_to_spliced);
    define_method(rt, arr_proto, "with", proto_with);
    define_method(rt, arr_proto, "every", proto_every);
    define_method(rt, arr_proto, "some", proto_some);
    define_method(rt, arr_proto, "at", proto_at);
    define_method(rt, arr_proto, "toString", proto_to_string);
    let iter_fn = rt
        .heap
        .register_native_fn(AtomId::ITERATOR, proto_array_iterator);
    rt.heap.set_own_property_with_flags(
        arr_proto,
        crate::arena::SymbolId::ITERATOR.into(),
        JsValue::from_native_fn(iter_fn),
        PropertyFlags::BUILTIN_METHOD,
    );

    let ctor_id = rt.heap.register_native_ctor(AtomId::ARRAY, ctor_array);
    let ctor_val = JsValue::from_native_fn(ctor_id);
    let backing = rt.heap.ensure_native_backing_object(ctor_id, obj_proto);
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(arr_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        arr_proto,
        AtomId::CONSTRUCTOR.into(),
        ctor_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    define_method(rt, backing, "isArray", static_is_array);
    define_method(rt, backing, "of", static_of);
    define_method(rt, backing, "from", static_from);

    rt.set_global(realm, AtomId::ARRAY, ctor_val);
}

fn ctor_array(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    rt.gc_safepoint()?;
    if args.len() == 1 && args[0].is_number() {
        let len = args[0].as_number().unwrap();
        if !len.is_finite() || len < 0.0 || len.fract() != 0.0 {
            return Err(VmError::RangeError("invalid array length".into()));
        }
        let n = len as usize;
        let arr = rt.heap.alloc_array(vec![JsValue::UNDEFINED; n]);
        return Ok(JsValue::from_array(arr));
    }
    let arr = rt.heap.alloc_array(args.to_vec());
    Ok(JsValue::from_array(arr))
}

fn static_is_array(
    _rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_bool(
        args.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .is_array(),
    ))
}

fn static_of(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    rt.gc_safepoint()?;
    Ok(JsValue::from_array(rt.heap.alloc_array(args.to_vec())))
}

fn static_from(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let src = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let map_fn = args.get(1).copied().filter(|v| v.is_function());
    let this_arg = args.get(2).copied().unwrap_or(JsValue::UNDEFINED);
    let root_start = rt.roots.len();
    rt.push_root(src);
    if let Some(cb) = map_fn {
        rt.push_root(cb);
    }
    rt.push_root(this_arg);
    let mut items = if let Some(arr_id) = src.as_array() {
        rt.heap.arrays.get(arr_id.0).elements.clone()
    } else if src.is_string() {
        let s = rt.format_value(src);
        let mut out = Vec::new();
        for ch in s.chars() {
            let mut buf = [0u8; 4];
            let part = ch.encode_utf8(&mut buf);
            let v = rt.alloc_string_value(part);
            rt.push_root(v);
            out.push(v);
        }
        out
    } else if let Ok(collected) = rt.collect_iterable(realm, src) {
        collected
    } else if let Some(obj_id) = src.as_object() {
        let len_val = rt.get_object_prop_with_getter(realm, obj_id, AtomId::LENGTH.into())?;
        let len = len_val.to_number_lossy().max(0.0) as usize;
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            let k_atom = rt.atoms.intern(&i.to_string());
            let v = rt.get_object_prop_with_getter(realm, obj_id, k_atom.into())?;
            rt.push_root(v);
            out.push(v);
        }
        out
    } else {
        Vec::new()
    };
    for &it in &items {
        rt.push_root(it);
    }
    if let Some(cb) = map_fn {
        let mut mapped = Vec::with_capacity(items.len());
        for (i, item) in items.drain(..).enumerate() {
            let res = rt.call_value(realm, cb, this_arg, &[item, JsValue::from_int32(i as i32)])?;
            rt.push_root(res);
            mapped.push(res);
        }
        rt.gc_safepoint()?;
        let out_arr = JsValue::from_array(rt.heap.alloc_array(mapped));
        rt.pop_roots(root_start);
        return Ok(out_arr);
    }
    rt.gc_safepoint()?;
    let out_arr = JsValue::from_array(rt.heap.alloc_array(items));
    rt.pop_roots(root_start);
    Ok(out_arr)
}

fn require_array(this: JsValue) -> Result<crate::arena::ArrayId, VmError> {
    this.as_array()
        .ok_or_else(|| VmError::TypeError("Array method called on non-array".into()))
}

fn ensure_mutable_array(rt: &Runtime, id: crate::arena::ArrayId) -> Result<(), VmError> {
    if rt.heap.arrays.get(id.0).frozen {
        Err(VmError::TypeError("Cannot modify frozen array".into()))
    } else {
        Ok(())
    }
}

fn normalize_index(idx: i64, len: usize) -> usize {
    if idx < 0 {
        (len as i64 + idx).max(0) as usize
    } else {
        (idx as usize).min(len)
    }
}

fn proto_push(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    ensure_mutable_array(rt, id)?;
    for &arg in args {
        rt.heap.write_barrier(arg);
    }
    let arr = rt.heap.arrays.get_mut(id.0);
    arr.elements.extend_from_slice(args);
    Ok(JsValue::from_int32(arr.elements.len() as i32))
}

fn proto_pop(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    ensure_mutable_array(rt, id)?;
    Ok(rt
        .heap
        .arrays
        .get_mut(id.0)
        .elements
        .pop()
        .unwrap_or(JsValue::UNDEFINED))
}

fn proto_shift(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    ensure_mutable_array(rt, id)?;
    let els = &mut rt.heap.arrays.get_mut(id.0).elements;
    if els.is_empty() {
        Ok(JsValue::UNDEFINED)
    } else {
        Ok(els.remove(0))
    }
}

fn proto_unshift(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    ensure_mutable_array(rt, id)?;
    for &arg in args {
        rt.heap.write_barrier(arg);
    }
    let els = &mut rt.heap.arrays.get_mut(id.0).elements;
    for &arg in args.iter().rev() {
        els.insert(0, arg);
    }
    Ok(JsValue::from_int32(els.len() as i32))
}

fn proto_slice(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let els = &rt.heap.arrays.get(id.0).elements;
    let len = els.len();
    let start = args
        .first()
        .map(|v| normalize_index(v.to_number_lossy() as i64, len))
        .unwrap_or(0);
    let end = args
        .get(1)
        .filter(|v| !v.is_undefined())
        .map(|v| normalize_index(v.to_number_lossy() as i64, len))
        .unwrap_or(len);
    let sliced = if start < end {
        els[start..end].to_vec()
    } else {
        Vec::new()
    };
    rt.gc_safepoint()?;
    Ok(JsValue::from_array(rt.heap.alloc_array(sliced)))
}

fn proto_splice(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    ensure_mutable_array(rt, id)?;
    let insert = if args.len() > 2 { &args[2..] } else { &[] };
    for &arg in insert {
        rt.heap.write_barrier(arg);
    }
    let els = &mut rt.heap.arrays.get_mut(id.0).elements;
    let len = els.len();
    let start = args
        .first()
        .map(|v| normalize_index(v.to_number_lossy() as i64, len))
        .unwrap_or(0);
    let delete_count = match args.get(1) {
        None => len.saturating_sub(start),
        Some(v) => (v.to_number_lossy().max(0.0) as usize).min(len.saturating_sub(start)),
    };
    let removed: Vec<JsValue> = els
        .splice(start..start + delete_count, insert.iter().copied())
        .collect();
    rt.gc_safepoint()?;
    Ok(JsValue::from_array(rt.heap.alloc_array(removed)))
}

fn proto_concat(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let mut out = rt.heap.arrays.get(id.0).elements.clone();
    for &arg in args {
        if let Some(other) = arg.as_array() {
            out.extend_from_slice(&rt.heap.arrays.get(other.0).elements);
        } else {
            out.push(arg);
        }
    }
    rt.gc_safepoint()?;
    Ok(JsValue::from_array(rt.heap.alloc_array(out)))
}

fn proto_index_of(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let needle = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let from = args
        .get(1)
        .map(|v| normalize_index(v.to_number_lossy() as i64, els.len()))
        .unwrap_or(0);
    for (i, &el) in els.iter().enumerate().skip(from) {
        if rt.strict_eq(el, needle) {
            return Ok(JsValue::from_int32(i as i32));
        }
    }
    Ok(JsValue::from_int32(-1))
}

fn proto_last_index_of(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let needle = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let els = rt.heap.arrays.get(id.0).elements.clone();
    for (i, &el) in els.iter().enumerate().rev() {
        if rt.strict_eq(el, needle) {
            return Ok(JsValue::from_int32(i as i32));
        }
    }
    Ok(JsValue::from_int32(-1))
}

fn proto_includes(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let needle = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let els = rt.heap.arrays.get(id.0).elements.clone();
    for &el in &els {
        if same_value_zero(rt, el, needle) {
            return Ok(JsValue::TRUE);
        }
    }
    Ok(JsValue::FALSE)
}

fn same_value_zero(rt: &Runtime, a: JsValue, b: JsValue) -> bool {
    if a.is_number() && b.is_number() {
        let x = a.as_number().unwrap();
        let y = b.as_number().unwrap();
        if x.is_nan() && y.is_nan() {
            return true;
        }
        return x == y;
    }
    rt.strict_eq(a, b)
}

fn proto_join(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let sep = match args.first().copied() {
        None => ",".to_string(),
        Some(v) if v.is_undefined() => ",".to_string(),
        Some(v) => rt.format_value(v),
    };
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let mut parts = Vec::with_capacity(els.len());
    for el in els {
        if el.is_nullish() {
            parts.push(String::new());
        } else {
            parts.push(rt.format_value(el));
        }
    }
    let joined = parts.join(&sep);
    Ok(rt.alloc_string_value(&joined))
}

fn proto_to_string(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    proto_join(rt, realm, this, &[])
}

fn proto_reverse(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    ensure_mutable_array(rt, id)?;
    rt.heap.arrays.get_mut(id.0).elements.reverse();
    Ok(this)
}

fn proto_sort(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    ensure_mutable_array(rt, id)?;
    let cmp = args.first().copied().filter(|v| !v.is_undefined());
    let mut els = rt.heap.arrays.get(id.0).elements.clone();
    let root_mark = rt.push_root(this);
    if let Some(cb) = cmp {
        if !cb.is_function() {
            rt.pop_roots(root_mark);
            return Err(VmError::TypeError(
                "sort comparator must be a function".into(),
            ));
        }
        rt.push_root(cb);
        // Insertion sort avoids holding borrows across JS comparator calls.
        for i in 1..els.len() {
            let key = els[i];
            let mut j = i;
            while j > 0 {
                let res = rt.call_value(realm, cb, JsValue::UNDEFINED, &[els[j - 1], key]);
                let ord = match res {
                    Ok(v) => v.to_number_lossy(),
                    Err(e) => {
                        rt.pop_roots(root_mark);
                        return Err(e);
                    }
                };
                if ord > 0.0 {
                    els[j] = els[j - 1];
                    j -= 1;
                } else {
                    break;
                }
            }
            els[j] = key;
        }
    } else {
        els.sort_by(|&a, &b| {
            let sa = rt.format_value(a);
            let sb = rt.format_value(b);
            sa.cmp(&sb)
        });
    }
    let _ = Ordering::Equal;
    rt.pop_roots(root_mark);
    rt.heap.arrays.get_mut(id.0).elements = els;
    Ok(this)
}

fn proto_fill(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    ensure_mutable_array(rt, id)?;
    let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    rt.heap.write_barrier(val);
    let els = &mut rt.heap.arrays.get_mut(id.0).elements;
    let len = els.len();
    let start = args
        .get(1)
        .map(|v| normalize_index(v.to_number_lossy() as i64, len))
        .unwrap_or(0);
    let end = args
        .get(2)
        .filter(|v| !v.is_undefined())
        .map(|v| normalize_index(v.to_number_lossy() as i64, len))
        .unwrap_or(len);
    for slot in els.iter_mut().take(end).skip(start) {
        *slot = val;
    }
    Ok(this)
}

fn flatten_into(rt: &Runtime, els: &[JsValue], depth: i32, out: &mut Vec<JsValue>) {
    for &el in els {
        if depth > 0 {
            if let Some(sub_id) = el.as_array() {
                let sub = rt.heap.arrays.get(sub_id.0).elements.clone();
                flatten_into(rt, &sub, depth - 1, out);
                continue;
            }
        }
        out.push(el);
    }
}

fn proto_flat(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let depth = args
        .first()
        .filter(|v| !v.is_undefined())
        .map(|v| v.to_number_lossy() as i32)
        .unwrap_or(1);
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let mut out = Vec::new();
    flatten_into(rt, &els, depth, &mut out);
    rt.gc_safepoint()?;
    Ok(JsValue::from_array(rt.heap.alloc_array(out)))
}

fn proto_for_each(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "forEach callback must be a function".into(),
        ));
    }
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let root_mark = rt.push_root(this);
    rt.push_root(cb);
    for (i, el) in els.into_iter().enumerate() {
        if let Err(e) = rt.call_value(
            realm,
            cb,
            JsValue::UNDEFINED,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            rt.pop_roots(root_mark);
            return Err(e);
        }
    }
    rt.pop_roots(root_mark);
    Ok(JsValue::UNDEFINED)
}

fn proto_map(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError("map callback must be a function".into()));
    }
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let mut out = Vec::with_capacity(els.len());
    let root_mark = rt.push_root(this);
    rt.push_root(cb);
    for (i, el) in els.into_iter().enumerate() {
        let mapped = match rt.call_value(
            realm,
            cb,
            JsValue::UNDEFINED,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root_mark);
                return Err(e);
            }
        };
        rt.push_root(mapped);
        out.push(mapped);
    }
    rt.gc_safepoint()?;
    let out_arr = JsValue::from_array(rt.heap.alloc_array(out));
    rt.pop_roots(root_mark);
    Ok(out_arr)
}

fn proto_filter(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "filter callback must be a function".into(),
        ));
    }
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let mut out = Vec::new();
    let root_mark = rt.push_root(this);
    rt.push_root(cb);
    for (i, el) in els.into_iter().enumerate() {
        let keep = match rt.call_value(
            realm,
            cb,
            JsValue::UNDEFINED,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root_mark);
                return Err(e);
            }
        };
        if rt.is_truthy(keep) {
            rt.push_root(el);
            out.push(el);
        }
    }
    rt.gc_safepoint()?;
    let out_arr = JsValue::from_array(rt.heap.alloc_array(out));
    rt.pop_roots(root_mark);
    Ok(out_arr)
}

fn proto_reduce(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "reduce callback must be a function".into(),
        ));
    }
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let (mut acc, start_idx) = if let Some(&init) = args.get(1) {
        (init, 0)
    } else if !els.is_empty() {
        (els[0], 1)
    } else {
        return Err(VmError::TypeError(
            "reduce of empty array with no initial value".into(),
        ));
    };
    let root_mark = rt.push_root(this);
    rt.push_root(cb);
    for (i, &el) in els.iter().enumerate().skip(start_idx) {
        let acc_root = rt.push_root(acc);
        let res = rt.call_value(
            realm,
            cb,
            JsValue::UNDEFINED,
            &[acc, el, JsValue::from_int32(i as i32), this],
        );
        rt.pop_roots(acc_root);
        acc = match res {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root_mark);
                return Err(e);
            }
        };
    }
    rt.pop_roots(root_mark);
    Ok(acc)
}

fn proto_reduce_right(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "reduceRight callback must be a function".into(),
        ));
    }
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let (mut acc, start) = if let Some(&init) = args.get(1) {
        (init, els.len())
    } else if !els.is_empty() {
        (els[els.len() - 1], els.len() - 1)
    } else {
        return Err(VmError::TypeError(
            "reduceRight of empty array with no initial value".into(),
        ));
    };
    let root_mark = rt.push_root(this);
    rt.push_root(cb);
    for i in (0..start).rev() {
        let acc_root = rt.push_root(acc);
        let res = rt.call_value(
            realm,
            cb,
            JsValue::UNDEFINED,
            &[acc, els[i], JsValue::from_int32(i as i32), this],
        );
        rt.pop_roots(acc_root);
        acc = match res {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root_mark);
                return Err(e);
            }
        };
    }
    rt.pop_roots(root_mark);
    Ok(acc)
}

fn proto_find(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "find callback must be a function".into(),
        ));
    }
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let root_mark = rt.push_root(this);
    rt.push_root(cb);
    for (i, el) in els.into_iter().enumerate() {
        let found = match rt.call_value(
            realm,
            cb,
            JsValue::UNDEFINED,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root_mark);
                return Err(e);
            }
        };
        if rt.is_truthy(found) {
            rt.pop_roots(root_mark);
            return Ok(el);
        }
    }
    rt.pop_roots(root_mark);
    Ok(JsValue::UNDEFINED)
}

fn proto_find_index(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "findIndex callback must be a function".into(),
        ));
    }
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let root_mark = rt.push_root(this);
    rt.push_root(cb);
    for (i, el) in els.into_iter().enumerate() {
        let found = match rt.call_value(
            realm,
            cb,
            JsValue::UNDEFINED,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root_mark);
                return Err(e);
            }
        };
        if rt.is_truthy(found) {
            rt.pop_roots(root_mark);
            return Ok(JsValue::from_int32(i as i32));
        }
    }
    rt.pop_roots(root_mark);
    Ok(JsValue::from_int32(-1))
}

fn proto_flat_map(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let this_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "flatMap callback must be a function".into(),
        ));
    }
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let root_mark = rt.push_root(this);
    rt.push_root(cb);
    rt.push_root(this_arg);
    let mut out = Vec::new();
    for (i, el) in els.into_iter().enumerate() {
        let mapped = match rt.call_value(
            realm,
            cb,
            this_arg,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root_mark);
                return Err(e);
            }
        };
        if let Some(sub) = mapped.as_array() {
            let sub_els = rt.heap.arrays.get(sub.0).elements.clone();
            for v in sub_els {
                rt.push_root(v);
                out.push(v);
            }
        } else {
            rt.push_root(mapped);
            out.push(mapped);
        }
    }
    rt.gc_safepoint()?;
    let out_arr = JsValue::from_array(rt.heap.alloc_array(out));
    rt.pop_roots(root_mark);
    Ok(out_arr)
}

fn proto_find_last(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let this_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "findLast callback must be a function".into(),
        ));
    }
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let root_mark = rt.push_root(this);
    rt.push_root(cb);
    rt.push_root(this_arg);
    for (i, el) in els.into_iter().enumerate().rev() {
        let found = match rt.call_value(
            realm,
            cb,
            this_arg,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root_mark);
                return Err(e);
            }
        };
        if rt.is_truthy(found) {
            rt.pop_roots(root_mark);
            return Ok(el);
        }
    }
    rt.pop_roots(root_mark);
    Ok(JsValue::UNDEFINED)
}

fn proto_find_last_index(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let this_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "findLastIndex callback must be a function".into(),
        ));
    }
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let root_mark = rt.push_root(this);
    rt.push_root(cb);
    rt.push_root(this_arg);
    for (i, el) in els.into_iter().enumerate().rev() {
        let found = match rt.call_value(
            realm,
            cb,
            this_arg,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root_mark);
                return Err(e);
            }
        };
        if rt.is_truthy(found) {
            rt.pop_roots(root_mark);
            return Ok(JsValue::from_int32(i as i32));
        }
    }
    rt.pop_roots(root_mark);
    Ok(JsValue::from_int32(-1))
}

fn proto_to_reversed(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let mut els = rt.heap.arrays.get(id.0).elements.clone();
    els.reverse();
    let root = rt.push_root(this);
    for &v in &els {
        rt.push_root(v);
    }
    rt.gc_safepoint()?;
    let arr = JsValue::from_array(rt.heap.alloc_array(els));
    rt.pop_roots(root);
    Ok(arr)
}

fn proto_to_sorted(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let copy = JsValue::from_array(rt.heap.alloc_array(els));
    let root = rt.push_root(copy);
    let res = proto_sort(rt, realm, copy, args);
    rt.pop_roots(root);
    res
}

fn proto_to_spliced(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let mut els = rt.heap.arrays.get(id.0).elements.clone();
    let len = els.len();
    let start = args
        .first()
        .map(|v| normalize_index(v.to_number_lossy() as i64, len))
        .unwrap_or(0);
    let delete_count = match args.get(1) {
        None if args.is_empty() => 0,
        None => len.saturating_sub(start),
        Some(v) => (v.to_number_lossy().max(0.0) as usize).min(len.saturating_sub(start)),
    };
    let insert = if args.len() > 2 { &args[2..] } else { &[] };
    els.splice(start..start + delete_count, insert.iter().copied());
    let root = rt.push_root(this);
    for &v in &els {
        rt.push_root(v);
    }
    rt.gc_safepoint()?;
    let arr = JsValue::from_array(rt.heap.alloc_array(els));
    rt.pop_roots(root);
    Ok(arr)
}

fn proto_with(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let mut els = rt.heap.arrays.get(id.0).elements.clone();
    let len = els.len() as i64;
    let raw = args
        .first()
        .map(|v| v.to_number_lossy() as i64)
        .unwrap_or(0);
    let idx = if raw < 0 { len + raw } else { raw };
    if idx < 0 || idx >= len {
        return Err(VmError::RangeError(
            "Invalid index for Array.prototype.with".into(),
        ));
    }
    let val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    els[idx as usize] = val;
    let root = rt.push_root(this);
    for &v in &els {
        rt.push_root(v);
    }
    rt.gc_safepoint()?;
    let arr = JsValue::from_array(rt.heap.alloc_array(els));
    rt.pop_roots(root);
    Ok(arr)
}

fn proto_every(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "every callback must be a function".into(),
        ));
    }
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let root_mark = rt.push_root(this);
    rt.push_root(cb);
    for (i, el) in els.into_iter().enumerate() {
        let ok = match rt.call_value(
            realm,
            cb,
            JsValue::UNDEFINED,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root_mark);
                return Err(e);
            }
        };
        if !rt.is_truthy(ok) {
            rt.pop_roots(root_mark);
            return Ok(JsValue::FALSE);
        }
    }
    rt.pop_roots(root_mark);
    Ok(JsValue::TRUE)
}

fn proto_some(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "some callback must be a function".into(),
        ));
    }
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let root_mark = rt.push_root(this);
    rt.push_root(cb);
    for (i, el) in els.into_iter().enumerate() {
        let ok = match rt.call_value(
            realm,
            cb,
            JsValue::UNDEFINED,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root_mark);
                return Err(e);
            }
        };
        if rt.is_truthy(ok) {
            rt.pop_roots(root_mark);
            return Ok(JsValue::TRUE);
        }
    }
    rt.pop_roots(root_mark);
    Ok(JsValue::FALSE)
}

fn proto_at(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let id = require_array(this)?;
    let els = &rt.heap.arrays.get(id.0).elements;
    let len = els.len() as i64;
    let raw = args
        .first()
        .map(|v| v.to_number_lossy() as i64)
        .unwrap_or(0);
    let idx = if raw < 0 { len + raw } else { raw };
    if idx < 0 || idx >= len {
        Ok(JsValue::UNDEFINED)
    } else {
        Ok(els[idx as usize])
    }
}

fn proto_array_iterator(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let proto = rt.realms[realm.0 as usize].object_proto;
    let iter_obj = rt.heap.alloc_object(Some(proto));
    rt.heap.set_own_property(iter_obj, AtomId::VALUE, this);
    let idx_atom = rt.atoms.intern("__idx");
    rt.heap
        .set_own_property(iter_obj, idx_atom, JsValue::from_int32(0));
    define_method(rt, iter_obj, "next", array_iter_next);
    Ok(JsValue::from_object(iter_obj))
}

fn array_iter_next(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(iter_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "iterator.next called on non-object".into(),
        ));
    };
    let arr_val = rt.heap.get_property(iter_id, AtomId::VALUE);
    let idx_atom = rt.atoms.intern("__idx");
    let idx = rt
        .heap
        .get_property(iter_id, idx_atom)
        .as_int32()
        .unwrap_or(0) as usize;
    let proto = rt.realms[realm.0 as usize].object_proto;
    let res = rt.heap.alloc_object(Some(proto));
    if let Some(arr_id) = arr_val.as_array() {
        let len = rt.heap.arrays.get(arr_id.0).elements.len();
        if idx < len {
            let v = rt.heap.arrays.get(arr_id.0).elements[idx];
            rt.heap
                .set_own_property(iter_id, idx_atom, JsValue::from_int32((idx + 1) as i32));
            rt.heap.set_own_property(res, AtomId::VALUE, v);
            rt.heap.set_own_property(res, AtomId::DONE, JsValue::FALSE);
            return Ok(JsValue::from_object(res));
        }
    }
    rt.heap
        .set_own_property(res, AtomId::VALUE, JsValue::UNDEFINED);
    rt.heap.set_own_property(res, AtomId::DONE, JsValue::TRUE);
    Ok(JsValue::from_object(res))
}
