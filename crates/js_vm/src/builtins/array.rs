use std::cmp::Ordering;

use js_common::AtomId;

use crate::arena::RealmId;
use crate::builtins::define_method;
use crate::embedder::VmError;
use crate::shape::{PropKey, PropertyFlags};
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
    define_method(rt, arr_proto, "copyWithin", proto_copy_within);
    define_method(rt, arr_proto, "keys", proto_keys);
    define_method(rt, arr_proto, "values", proto_values);
    define_method(rt, arr_proto, "entries", proto_entries);
    define_method(rt, arr_proto, "toLocaleString", proto_to_locale_string);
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

fn check_array_len(len: usize, message: &str) -> Result<usize, VmError> {
    let bytes = len
        .checked_mul(std::mem::size_of::<JsValue>())
        .ok_or_else(|| VmError::RangeError(message.into()))?;
    if bytes > crate::vm::MAX_SINGLE_ALLOC_BYTES {
        return Err(VmError::RangeError(message.into()));
    }
    Ok(bytes)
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
        if len > usize::MAX as f64 {
            return Err(VmError::RangeError("invalid array length".into()));
        }
        let n = len as usize;
        let bytes = check_array_len(n, "invalid array length")?;
        rt.ensure_heap_bytes(bytes.saturating_add(32))?;
        let mut elements = Vec::new();
        elements
            .try_reserve_exact(n)
            .map_err(|_| VmError::OutOfMemory)?;
        elements.resize(n, JsValue::UNDEFINED);
        let arr = rt.heap.alloc_array(elements);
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
    let mut work = 0usize;
    let mut items = if let Some(arr_id) = src.as_array() {
        let elems = rt.heap.arrays.get(arr_id.0).elements.clone();
        for &v in &elems {
            if let Err(err) = rt.work_step(&mut work) {
                rt.pop_roots(root_start);
                return Err(err);
            }
            rt.push_root(v);
        }
        elems
    } else if src.is_string() {
        let units = crate::string::js_string_utf16(rt, src).unwrap_or_default();
        let mut out = Vec::new();
        let mut i = 0usize;
        while i < units.len() {
            if let Err(err) = rt.alloc_work_step(&mut work) {
                rt.pop_roots(root_start);
                return Err(err);
            }
            if (work & 1023) == 0 {
                let extra = out.len().saturating_mul(std::mem::size_of::<JsValue>());
                if let Err(err) = rt.ensure_heap_bytes(extra) {
                    rt.pop_roots(root_start);
                    return Err(err);
                }
            }
            let width = crate::string::next_utf16_code_point_width(&units, i);
            let v = crate::string::alloc_js_string_utf16(rt, &units[i..i + width]);
            rt.push_root(v);
            out.push(v);
            i += width;
        }
        out
    } else {
        match rt.collect_iterable(realm, src) {
            Ok(collected) => {
                for &it in &collected {
                    if let Err(err) = rt.work_step(&mut work) {
                        rt.pop_roots(root_start);
                        return Err(err);
                    }
                    rt.push_root(it);
                }
                collected
            }
            Err(err @ (VmError::Interrupted | VmError::OutOfMemory)) => {
                rt.pop_roots(root_start);
                return Err(err);
            }
            Err(_) => {
                if let Some(obj_id) = src.as_object() {
                    let len_val = match rt.get_object_prop_with_getter(
                        realm,
                        obj_id,
                        AtomId::LENGTH.into(),
                    ) {
                        Ok(v) => v,
                        Err(err) => {
                            rt.pop_roots(root_start);
                            return Err(err);
                        }
                    };
                    let len_f = len_val.to_number_lossy();
                    if len_f.is_nan() || len_f <= 0.0 {
                        Vec::new()
                    } else {
                        if !len_f.is_finite() {
                            rt.pop_roots(root_start);
                            return Err(VmError::RangeError("Invalid array length".into()));
                        }
                        let len_trunc = len_f.trunc();
                        let max_len = (crate::vm::MAX_SINGLE_ALLOC_BYTES
                            / std::mem::size_of::<JsValue>())
                            as f64;
                        if len_trunc > max_len {
                            rt.pop_roots(root_start);
                            return Err(VmError::RangeError("Invalid array length".into()));
                        }
                        let len = len_trunc as usize;
                        let bytes = match check_array_len(len, "Invalid array length") {
                            Ok(b) => b,
                            Err(err) => {
                                rt.pop_roots(root_start);
                                return Err(err);
                            }
                        };
                        if let Err(err) = rt.ensure_heap_bytes(bytes) {
                            rt.pop_roots(root_start);
                            return Err(err);
                        }
                        let mut out = Vec::new();
                        if out.try_reserve_exact(len).is_err() {
                            rt.pop_roots(root_start);
                            return Err(VmError::OutOfMemory);
                        }
                        for i in 0..len {
                            if let Err(err) = rt.alloc_work_step(&mut work) {
                                rt.pop_roots(root_start);
                                return Err(err);
                            }
                            if (work & 1023) == 0 {
                                let extra =
                                    out.len().saturating_mul(std::mem::size_of::<JsValue>());
                                if let Err(err) = rt.ensure_heap_bytes(extra) {
                                    rt.pop_roots(root_start);
                                    return Err(err);
                                }
                            }
                            let k_atom = rt.atoms.intern(&i.to_string());
                            let v = match rt.get_object_prop_with_getter(
                                realm,
                                obj_id,
                                k_atom.into(),
                            ) {
                                Ok(v) => v,
                                Err(err) => {
                                    rt.pop_roots(root_start);
                                    return Err(err);
                                }
                            };
                            rt.push_root(v);
                            out.push(v);
                        }
                        out
                    }
                } else {
                    Vec::new()
                }
            }
        }
    };
    if let Some(cb) = map_fn {
        let mapped_bytes = match check_array_len(items.len(), "Invalid array length") {
            Ok(b) => b,
            Err(err) => {
                rt.pop_roots(root_start);
                return Err(err);
            }
        };
        if let Err(err) = rt.ensure_heap_bytes(mapped_bytes) {
            rt.pop_roots(root_start);
            return Err(err);
        }
        let mut mapped = Vec::new();
        if mapped.try_reserve_exact(items.len()).is_err() {
            rt.pop_roots(root_start);
            return Err(VmError::OutOfMemory);
        }
        for (i, item) in items.drain(..).enumerate() {
            if let Err(err) = rt.work_step(&mut work) {
                rt.pop_roots(root_start);
                return Err(err);
            }
            let res =
                match rt.call_value(realm, cb, this_arg, &[item, JsValue::from_int32(i as i32)]) {
                    Ok(v) => v,
                    Err(err) => {
                        rt.pop_roots(root_start);
                        return Err(err);
                    }
                };
            rt.push_root(res);
            mapped.push(res);
        }
        if let Err(err) = rt.gc_safepoint() {
            rt.pop_roots(root_start);
            return Err(err);
        }
        let out_arr = JsValue::from_array(rt.heap.alloc_array(mapped));
        rt.pop_roots(root_start);
        return Ok(out_arr);
    }
    let out_bytes = match check_array_len(items.len(), "Invalid array length") {
        Ok(b) => b,
        Err(err) => {
            rt.pop_roots(root_start);
            return Err(err);
        }
    };
    if let Err(err) = rt.ensure_heap_bytes(out_bytes) {
        rt.pop_roots(root_start);
        return Err(err);
    }
    if let Err(err) = rt.gc_safepoint() {
        rt.pop_roots(root_start);
        return Err(err);
    }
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

fn to_length(f: f64) -> usize {
    if !f.is_finite() || f <= 0.0 {
        0
    } else {
        f.trunc().min(9_007_199_254_740_991.0) as usize
    }
}

fn index_key(rt: &mut Runtime, i: usize) -> PropKey {
    PropKey::Atom(rt.atoms.intern(&i.to_string()))
}

fn host_prop_get(
    rt: &mut Runtime,
    realm: RealmId,
    val: JsValue,
    atom: AtomId,
) -> Result<Option<JsValue>, VmError> {
    let Some(host_id) = val.as_host_object() else {
        return Ok(None);
    };
    let rc = std::rc::Rc::clone(rt.heap.host_objects.get(host_id.0));
    let res = rc.borrow().get_prop(rt, realm, atom);
    res
}

fn host_prop_set(
    rt: &mut Runtime,
    realm: RealmId,
    val: JsValue,
    atom: AtomId,
    value: JsValue,
) -> Result<(), VmError> {
    let Some(host_id) = val.as_host_object() else {
        return Ok(());
    };
    let rc = std::rc::Rc::clone(rt.heap.host_objects.get(host_id.0));
    let res = rc.borrow_mut().set_prop(rt, realm, atom, value);
    res?;
    Ok(())
}

fn check_array_like_length(len: usize) -> Result<usize, VmError> {
    let max_len = crate::vm::MAX_SINGLE_ALLOC_BYTES / std::mem::size_of::<JsValue>();
    if len > max_len {
        return Err(VmError::RangeError("Invalid array length".into()));
    }
    Ok(len)
}

fn array_like_len(rt: &mut Runtime, realm: RealmId, this: JsValue) -> Result<usize, VmError> {
    if let Some(arr) = this.as_array() {
        return Ok(rt.heap.arrays.get(arr.0).elements.len());
    }
    if let Some(obj) = this.as_object() {
        let v = rt.get_object_prop_with_getter(realm, obj, AtomId::LENGTH.into())?;
        return check_array_like_length(to_length(v.to_number_lossy()));
    }
    if this.is_host_object() {
        let v = host_prop_get(rt, realm, this, AtomId::LENGTH)?.unwrap_or(JsValue::UNDEFINED);
        return check_array_like_length(to_length(v.to_number_lossy()));
    }
    Err(VmError::TypeError(
        "Array method called on non-object".into(),
    ))
}

fn array_like_get(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    i: usize,
) -> Result<JsValue, VmError> {
    if let Some(arr) = this.as_array() {
        return Ok(rt
            .heap
            .arrays
            .get(arr.0)
            .elements
            .get(i)
            .copied()
            .unwrap_or(JsValue::UNDEFINED));
    }
    if let Some(obj) = this.as_object() {
        let key = index_key(rt, i);
        return rt.get_object_prop_with_getter(realm, obj, key);
    }
    if this.is_host_object() {
        let atom = rt.atoms.intern(&i.to_string());
        return Ok(host_prop_get(rt, realm, this, atom)?.unwrap_or(JsValue::UNDEFINED));
    }
    Ok(JsValue::UNDEFINED)
}

fn array_like_set(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    i: usize,
    val: JsValue,
) -> Result<(), VmError> {
    if let Some(arr) = this.as_array() {
        if rt.heap.arrays.get(arr.0).frozen {
            return Err(VmError::TypeError("Cannot modify frozen array".into()));
        }
        rt.heap.write_barrier(val);
        let els = &mut rt.heap.arrays.get_mut(arr.0).elements;
        if i < els.len() {
            els[i] = val;
        } else {
            while els.len() < i {
                els.push(JsValue::UNDEFINED);
            }
            els.push(val);
        }
        return Ok(());
    }
    if let Some(obj) = this.as_object() {
        let key = index_key(rt, i);
        return rt.set_object_prop_with_setter(realm, obj, key, val);
    }
    if this.is_host_object() {
        let atom = rt.atoms.intern(&i.to_string());
        return host_prop_set(rt, realm, this, atom, val);
    }
    Err(VmError::TypeError(
        "Array method called on non-object".into(),
    ))
}

fn array_like_delete(rt: &mut Runtime, realm: RealmId, this: JsValue, i: usize) {
    if let Some(obj) = this.as_object() {
        let key = index_key(rt, i);
        rt.heap.delete_own_property(obj, key);
    } else if let Some(arr) = this.as_array() {
        if !rt.heap.arrays.get(arr.0).frozen {
            let els = &mut rt.heap.arrays.get_mut(arr.0).elements;
            if i < els.len() {
                els[i] = JsValue::UNDEFINED;
            }
        }
    }
    let _ = realm;
}

fn set_array_like_len(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    len: usize,
) -> Result<(), VmError> {
    if let Some(obj) = this.as_object() {
        rt.set_object_prop_with_setter(
            realm,
            obj,
            AtomId::LENGTH.into(),
            JsValue::from_number(len as f64),
        )?;
    } else if this.is_host_object() {
        host_prop_set(
            rt,
            realm,
            this,
            AtomId::LENGTH,
            JsValue::from_number(len as f64),
        )?;
    }
    Ok(())
}

fn array_like_values(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
) -> Result<Vec<JsValue>, VmError> {
    let len = array_like_len(rt, realm, this)?;
    let mut out = Vec::with_capacity(len.min(4096));
    let mut work = 0usize;
    for i in 0..len {
        rt.work_step(&mut work)?;
        let v = array_like_get(rt, realm, this, i)?;
        rt.push_root(v);
        out.push(v);
    }
    Ok(out)
}

fn proto_push(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if this.as_array().is_none() {
        let len = array_like_len(rt, realm, this)?;
        let root = rt.push_root(this);
        let mut new_len = len;
        for &arg in args {
            rt.push_root(arg);
            if let Err(e) = array_like_set(rt, realm, this, new_len, arg) {
                rt.pop_roots(root);
                return Err(e);
            }
            new_len += 1;
        }
        let res = set_array_like_len(rt, realm, this, new_len);
        rt.pop_roots(root);
        res?;
        return Ok(JsValue::from_number(new_len as f64));
    }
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
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    if this.as_array().is_none() {
        let len = array_like_len(rt, realm, this)?;
        let root = rt.push_root(this);
        if len == 0 {
            let res = set_array_like_len(rt, realm, this, 0);
            rt.pop_roots(root);
            res?;
            return Ok(JsValue::UNDEFINED);
        }
        let last = match array_like_get(rt, realm, this, len - 1) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        rt.push_root(last);
        array_like_delete(rt, realm, this, len - 1);
        let res = set_array_like_len(rt, realm, this, len - 1);
        rt.pop_roots(root);
        res?;
        return Ok(last);
    }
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
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    if this.as_array().is_none() {
        let len = array_like_len(rt, realm, this)?;
        let root = rt.push_root(this);
        if len == 0 {
            let res = set_array_like_len(rt, realm, this, 0);
            rt.pop_roots(root);
            res?;
            return Ok(JsValue::UNDEFINED);
        }
        let first = match array_like_get(rt, realm, this, 0) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        rt.push_root(first);
        let mut work = 0usize;
        for i in 1..len {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            let v = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            rt.push_root(v);
            if let Err(e) = array_like_set(rt, realm, this, i - 1, v) {
                rt.pop_roots(root);
                return Err(e);
            }
        }
        array_like_delete(rt, realm, this, len - 1);
        let res = set_array_like_len(rt, realm, this, len - 1);
        rt.pop_roots(root);
        res?;
        return Ok(first);
    }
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
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if this.as_array().is_none() {
        let len = array_like_len(rt, realm, this)?;
        let root = rt.push_root(this);
        let n = args.len();
        let bytes = match check_array_len(len, "Invalid array length") {
            Ok(b) => b,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        if let Err(e) = rt.ensure_heap_bytes(bytes) {
            rt.pop_roots(root);
            return Err(e);
        }
        let mut vals = Vec::new();
        if vals.try_reserve_exact(len).is_err() {
            rt.pop_roots(root);
            return Err(VmError::OutOfMemory);
        }
        let mut work = 0usize;
        for i in 0..len {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            let v = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            rt.push_root(v);
            vals.push(v);
        }
        for &arg in args {
            rt.push_root(arg);
        }
        for (i, v) in vals.iter().enumerate() {
            if let Err(e) = array_like_set(rt, realm, this, i + n, *v) {
                rt.pop_roots(root);
                return Err(e);
            }
        }
        for (i, &arg) in args.iter().enumerate() {
            if let Err(e) = array_like_set(rt, realm, this, i, arg) {
                rt.pop_roots(root);
                return Err(e);
            }
        }
        let res = set_array_like_len(rt, realm, this, len + n);
        rt.pop_roots(root);
        res?;
        return Ok(JsValue::from_number((len + n) as f64));
    }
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
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if this.as_array().is_none() {
        let root = rt.push_root(this);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let start = args
            .first()
            .map(|v| normalize_index(v.to_number_lossy() as i64, len))
            .unwrap_or(0);
        let end = args
            .get(1)
            .filter(|v| !v.is_undefined())
            .map(|v| normalize_index(v.to_number_lossy() as i64, len))
            .unwrap_or(len);
        let count = end.saturating_sub(start);
        let bytes = match check_array_len(count, "Invalid array length") {
            Ok(b) => b,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        if let Err(e) = rt.ensure_heap_bytes(bytes) {
            rt.pop_roots(root);
            return Err(e);
        }
        let mut sliced = Vec::new();
        if sliced.try_reserve_exact(count).is_err() {
            rt.pop_roots(root);
            return Err(VmError::OutOfMemory);
        }
        let mut work = 0usize;
        for i in start..end {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            let v = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            rt.push_root(v);
            sliced.push(v);
        }
        if let Err(e) = rt.gc_safepoint() {
            rt.pop_roots(root);
            return Err(e);
        }
        let arr = JsValue::from_array(rt.heap.alloc_array(sliced));
        rt.pop_roots(root);
        return Ok(arr);
    }
    let id = require_array(this)?;
    let len = rt.heap.arrays.get(id.0).elements.len();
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
        let bytes = check_array_len(end - start, "Invalid array length")?;
        rt.ensure_heap_bytes(bytes)?;
        rt.heap.arrays.get(id.0).elements[start..end].to_vec()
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
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if this.as_array().is_none() {
        let root = rt.push_root(this);
        let mut out = Vec::new();
        let is_array_like = if let Some(o) = this.as_object() {
            rt.heap.has_property(o, AtomId::LENGTH.into())
        } else if this.is_host_object() {
            host_prop_get(rt, realm, this, AtomId::LENGTH)?.is_some()
        } else {
            false
        };
        if is_array_like {
            match array_like_values(rt, realm, this) {
                Ok(vals) => out.extend_from_slice(&vals),
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            }
        } else {
            rt.push_root(this);
            out.push(this);
        }
        let mut work = 0usize;
        for &arg in args {
            rt.push_root(arg);
            if let Some(other) = arg.as_array() {
                let els = rt.heap.arrays.get(other.0).elements.clone();
                for el in els {
                    if let Err(e) = rt.work_step(&mut work) {
                        rt.pop_roots(root);
                        return Err(e);
                    }
                    rt.push_root(el);
                    out.push(el);
                }
            } else {
                out.push(arg);
            }
        }
        let bytes = match check_array_len(out.len(), "Invalid array length") {
            Ok(b) => b,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        if let Err(e) = rt.ensure_heap_bytes(bytes) {
            rt.pop_roots(root);
            return Err(e);
        }
        if let Err(e) = rt.gc_safepoint() {
            rt.pop_roots(root);
            return Err(e);
        }
        let arr = JsValue::from_array(rt.heap.alloc_array(out));
        rt.pop_roots(root);
        return Ok(arr);
    }
    let id = require_array(this)?;
    let mut total_len = rt.heap.arrays.get(id.0).elements.len();
    for &arg in args {
        if let Some(other) = arg.as_array() {
            total_len = total_len.saturating_add(rt.heap.arrays.get(other.0).elements.len());
        } else {
            total_len = total_len.saturating_add(1);
        }
    }
    let bytes = check_array_len(total_len, "Invalid array length")?;
    rt.ensure_heap_bytes(bytes)?;
    let mut out = rt.heap.arrays.get(id.0).elements.clone();
    let mut work = 0usize;
    for &arg in args {
        if let Some(other) = arg.as_array() {
            let els = rt.heap.arrays.get(other.0).elements.clone();
            for el in els {
                rt.work_step(&mut work)?;
                out.push(el);
            }
        } else {
            out.push(arg);
        }
    }
    rt.gc_safepoint()?;
    Ok(JsValue::from_array(rt.heap.alloc_array(out)))
}

fn proto_index_of(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if this.as_array().is_none() {
        let root = rt.push_root(this);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let needle = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        rt.push_root(needle);
        let from = args
            .get(1)
            .map(|v| normalize_index(v.to_number_lossy() as i64, len))
            .unwrap_or(0);
        let mut work = 0usize;
        for i in from..len {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            let el = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            if rt.strict_eq(el, needle) {
                rt.pop_roots(root);
                return Ok(JsValue::from_int32(i as i32));
            }
        }
        rt.pop_roots(root);
        return Ok(JsValue::from_int32(-1));
    }
    let id = require_array(this)?;
    let needle = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let from = args
        .get(1)
        .map(|v| normalize_index(v.to_number_lossy() as i64, els.len()))
        .unwrap_or(0);
    let mut work = 0usize;
    for (i, &el) in els.iter().enumerate().skip(from) {
        rt.work_step(&mut work)?;
        if rt.strict_eq(el, needle) {
            return Ok(JsValue::from_int32(i as i32));
        }
    }
    Ok(JsValue::from_int32(-1))
}

fn proto_last_index_of(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if this.as_array().is_none() {
        let root = rt.push_root(this);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let needle = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        rt.push_root(needle);
        let mut i = len;
        let mut work = 0usize;
        while i > 0 {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            i -= 1;
            let el = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            if rt.strict_eq(el, needle) {
                rt.pop_roots(root);
                return Ok(JsValue::from_int32(i as i32));
            }
        }
        rt.pop_roots(root);
        return Ok(JsValue::from_int32(-1));
    }
    let id = require_array(this)?;
    let needle = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let mut work = 0usize;
    for (i, &el) in els.iter().enumerate().rev() {
        rt.work_step(&mut work)?;
        if rt.strict_eq(el, needle) {
            return Ok(JsValue::from_int32(i as i32));
        }
    }
    Ok(JsValue::from_int32(-1))
}

fn proto_includes(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if this.as_array().is_none() {
        let root = rt.push_root(this);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let needle = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        rt.push_root(needle);
        let from = args
            .get(1)
            .map(|v| normalize_index(v.to_number_lossy() as i64, len))
            .unwrap_or(0);
        let mut work = 0usize;
        for i in from..len {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            let el = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            if same_value_zero(rt, el, needle) {
                rt.pop_roots(root);
                return Ok(JsValue::TRUE);
            }
        }
        rt.pop_roots(root);
        return Ok(JsValue::FALSE);
    }
    let id = require_array(this)?;
    let needle = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let mut work = 0usize;
    for &el in &els {
        rt.work_step(&mut work)?;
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
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if this.as_array().is_none() {
        let root = rt.push_root(this);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let sep = match args.first().copied() {
            None => ",".to_string(),
            Some(v) if v.is_undefined() => ",".to_string(),
            Some(v) => {
                let s = rt.format_value(v);
                let owned = rt.alloc_string_value(&s);
                rt.push_root(owned);
                s
            }
        };
        let mut parts = Vec::with_capacity(len.min(4096));
        let mut work = 0usize;
        let mut est_len = 0usize;
        for i in 0..len {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            let el = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            let part = if el.is_nullish() {
                String::new()
            } else {
                rt.format_value(el)
            };
            est_len = est_len.saturating_add(part.len()).saturating_add(sep.len());
            if est_len > crate::vm::MAX_SINGLE_ALLOC_BYTES {
                rt.pop_roots(root);
                return Err(VmError::RangeError("Invalid string length".into()));
            }
            parts.push(part);
            if (work & 1023) == 0 {
                if let Err(e) = rt.ensure_heap_bytes(est_len.saturating_mul(2).saturating_add(24)) {
                    rt.pop_roots(root);
                    return Err(e);
                }
            }
        }
        if let Err(e) = rt.ensure_heap_bytes(est_len.saturating_mul(2).saturating_add(24)) {
            rt.pop_roots(root);
            return Err(e);
        }
        let joined = parts.join(&sep);
        let out = rt.alloc_string_value(&joined);
        rt.pop_roots(root);
        return Ok(out);
    }
    let id = require_array(this)?;
    let sep = match args.first().copied() {
        None => ",".to_string(),
        Some(v) if v.is_undefined() => ",".to_string(),
        Some(v) => rt.format_value(v),
    };
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let mut parts = Vec::with_capacity(els.len());
    let mut work = 0usize;
    let mut est_len = 0usize;
    for el in els {
        rt.work_step(&mut work)?;
        let part = if el.is_nullish() {
            String::new()
        } else {
            rt.format_value(el)
        };
        est_len = est_len.saturating_add(part.len()).saturating_add(sep.len());
        if est_len > crate::vm::MAX_SINGLE_ALLOC_BYTES {
            return Err(VmError::RangeError("Invalid string length".into()));
        }
        parts.push(part);
        if (work & 1023) == 0 {
            rt.ensure_heap_bytes(est_len.saturating_mul(2).saturating_add(24))?;
        }
    }
    rt.ensure_heap_bytes(est_len.saturating_mul(2).saturating_add(24))?;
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
    let els_len = rt.heap.arrays.get(id.0).elements.len();
    let bytes = check_array_len(els_len, "Invalid array length")?;
    rt.ensure_heap_bytes(bytes)?;
    let mut els = rt.heap.arrays.get(id.0).elements.clone();
    let root_mark = rt.push_root(this);
    let mut work = 0usize;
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
                if let Err(e) = rt.work_step(&mut work) {
                    rt.pop_roots(root_mark);
                    return Err(e);
                }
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
        let mut aborted = false;
        els.sort_by(|&a, &b| {
            if !aborted && rt.work_step(&mut work).is_err() {
                aborted = true;
            }
            if aborted {
                return Ordering::Equal;
            }
            let sa = rt.format_value(a);
            let sb = rt.format_value(b);
            sa.cmp(&sb)
        });
        if aborted {
            rt.pop_roots(root_mark);
            return Err(VmError::Interrupted);
        }
    }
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
    let len = rt.heap.arrays.get(id.0).elements.len();
    let start = args
        .get(1)
        .map(|v| normalize_index(v.to_number_lossy() as i64, len))
        .unwrap_or(0);
    let end = args
        .get(2)
        .filter(|v| !v.is_undefined())
        .map(|v| normalize_index(v.to_number_lossy() as i64, len))
        .unwrap_or(len);
    let mut work = 0usize;
    for i in start..end {
        rt.work_step(&mut work)?;
        rt.heap.arrays.get_mut(id.0).elements[i] = val;
    }
    Ok(this)
}

fn flatten_into(
    rt: &mut Runtime,
    els: &[JsValue],
    depth: i32,
    out: &mut Vec<JsValue>,
    work: &mut usize,
) -> Result<(), VmError> {
    for &el in els {
        rt.work_step(work)?;
        if depth > 0 {
            if let Some(sub_id) = el.as_array() {
                let sub = rt.heap.arrays.get(sub_id.0).elements.clone();
                flatten_into(rt, &sub, depth - 1, out, work)?;
                continue;
            }
        }
        out.push(el);
    }
    Ok(())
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
    let mut work = 0usize;
    flatten_into(rt, &els, depth, &mut out, &mut work)?;
    let bytes = check_array_len(out.len(), "Invalid array length")?;
    rt.ensure_heap_bytes(bytes)?;
    rt.gc_safepoint()?;
    Ok(JsValue::from_array(rt.heap.alloc_array(out)))
}

fn proto_for_each(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if this.as_array().is_none() {
        let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        if !cb.is_function() {
            return Err(VmError::TypeError(
                "forEach callback must be a function".into(),
            ));
        }
        let root = rt.push_root(this);
        rt.push_root(cb);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let mut work = 0usize;
        for i in 0..len {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            let el = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            rt.push_root(el);
            if let Err(e) = rt.call_value(
                realm,
                cb,
                JsValue::UNDEFINED,
                &[el, JsValue::from_int32(i as i32), this],
            ) {
                rt.pop_roots(root);
                return Err(e);
            }
        }
        rt.pop_roots(root);
        return Ok(JsValue::UNDEFINED);
    }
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
    let mut work = 0usize;
    for (i, el) in els.into_iter().enumerate() {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root_mark);
            return Err(e);
        }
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
    if this.as_array().is_none() {
        let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        if !cb.is_function() {
            return Err(VmError::TypeError("map callback must be a function".into()));
        }
        let root = rt.push_root(this);
        rt.push_root(cb);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let mut out = Vec::with_capacity(len.min(4096));
        let mut work = 0usize;
        for i in 0..len {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            let el = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            rt.push_root(el);
            let mapped = match rt.call_value(
                realm,
                cb,
                JsValue::UNDEFINED,
                &[el, JsValue::from_int32(i as i32), this],
            ) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            rt.push_root(mapped);
            out.push(mapped);
        }
        if let Err(e) = rt.gc_safepoint() {
            rt.pop_roots(root);
            return Err(e);
        }
        let arr = JsValue::from_array(rt.heap.alloc_array(out));
        rt.pop_roots(root);
        return Ok(arr);
    }
    let id = require_array(this)?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError("map callback must be a function".into()));
    }
    let els = rt.heap.arrays.get(id.0).elements.clone();
    let out_bytes = check_array_len(els.len(), "Invalid array length")?;
    rt.ensure_heap_bytes(out_bytes)?;
    let mut out = Vec::new();
    if out.try_reserve_exact(els.len()).is_err() {
        return Err(VmError::OutOfMemory);
    }
    let root_mark = rt.push_root(this);
    rt.push_root(cb);
    let mut work = 0usize;
    for (i, el) in els.into_iter().enumerate() {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root_mark);
            return Err(e);
        }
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
    if this.as_array().is_none() {
        let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        if !cb.is_function() {
            return Err(VmError::TypeError(
                "filter callback must be a function".into(),
            ));
        }
        let root = rt.push_root(this);
        rt.push_root(cb);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let mut out = Vec::new();
        let mut work = 0usize;
        for i in 0..len {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            let el = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            rt.push_root(el);
            let keep = match rt.call_value(
                realm,
                cb,
                JsValue::UNDEFINED,
                &[el, JsValue::from_int32(i as i32), this],
            ) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            if rt.is_truthy(keep) {
                out.push(el);
            }
        }
        if let Err(e) = rt.gc_safepoint() {
            rt.pop_roots(root);
            return Err(e);
        }
        let arr = JsValue::from_array(rt.heap.alloc_array(out));
        rt.pop_roots(root);
        return Ok(arr);
    }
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
    let mut work = 0usize;
    for (i, el) in els.into_iter().enumerate() {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root_mark);
            return Err(e);
        }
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
    if this.as_array().is_none() {
        let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        if !cb.is_function() {
            return Err(VmError::TypeError(
                "reduce callback must be a function".into(),
            ));
        }
        let root = rt.push_root(this);
        rt.push_root(cb);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let (mut acc, start) = if let Some(&init) = args.get(1) {
            (init, 0)
        } else if len > 0 {
            let first = match array_like_get(rt, realm, this, 0) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            (first, 1)
        } else {
            rt.pop_roots(root);
            return Err(VmError::TypeError(
                "reduce of empty array with no initial value".into(),
            ));
        };
        let mut acc_mark = rt.push_root(acc);
        for i in start..len {
            let el = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            let el_mark = rt.push_root(el);
            let res = rt.call_value(
                realm,
                cb,
                JsValue::UNDEFINED,
                &[acc, el, JsValue::from_int32(i as i32), this],
            );
            rt.pop_roots(el_mark);
            match res {
                Ok(v) => {
                    rt.pop_roots(acc_mark);
                    acc = v;
                    acc_mark = rt.push_root(acc);
                }
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            }
        }
        rt.pop_roots(root);
        return Ok(acc);
    }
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
    let mut work = 0usize;
    for (i, &el) in els.iter().enumerate().skip(start_idx) {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root_mark);
            return Err(e);
        }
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
    if this.as_array().is_none() {
        let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        if !cb.is_function() {
            return Err(VmError::TypeError(
                "reduceRight callback must be a function".into(),
            ));
        }
        let root = rt.push_root(this);
        rt.push_root(cb);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let (mut acc, end) = if let Some(&init) = args.get(1) {
            (init, len)
        } else if len > 0 {
            let last = match array_like_get(rt, realm, this, len - 1) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            (last, len - 1)
        } else {
            rt.pop_roots(root);
            return Err(VmError::TypeError(
                "reduceRight of empty array with no initial value".into(),
            ));
        };
        let mut acc_mark = rt.push_root(acc);
        let mut i = end;
        let mut work = 0usize;
        while i > 0 {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            i -= 1;
            let el = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            let el_mark = rt.push_root(el);
            let res = rt.call_value(
                realm,
                cb,
                JsValue::UNDEFINED,
                &[acc, el, JsValue::from_int32(i as i32), this],
            );
            rt.pop_roots(el_mark);
            match res {
                Ok(v) => {
                    rt.pop_roots(acc_mark);
                    acc = v;
                    acc_mark = rt.push_root(acc);
                }
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            }
        }
        let _ = acc_mark;
        rt.pop_roots(root);
        return Ok(acc);
    }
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
    let mut work = 0usize;
    for i in (0..start).rev() {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root_mark);
            return Err(e);
        }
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
    if this.as_array().is_none() {
        let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        if !cb.is_function() {
            return Err(VmError::TypeError(
                "find callback must be a function".into(),
            ));
        }
        let root = rt.push_root(this);
        rt.push_root(cb);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let mut work = 0usize;
        for i in 0..len {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            let el = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            rt.push_root(el);
            let found = match rt.call_value(
                realm,
                cb,
                JsValue::UNDEFINED,
                &[el, JsValue::from_int32(i as i32), this],
            ) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            if rt.is_truthy(found) {
                rt.pop_roots(root);
                return Ok(el);
            }
        }
        rt.pop_roots(root);
        return Ok(JsValue::UNDEFINED);
    }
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
    let mut work = 0usize;
    for (i, el) in els.into_iter().enumerate() {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root_mark);
            return Err(e);
        }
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
    if this.as_array().is_none() {
        let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        if !cb.is_function() {
            return Err(VmError::TypeError(
                "findIndex callback must be a function".into(),
            ));
        }
        let root = rt.push_root(this);
        rt.push_root(cb);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let mut work = 0usize;
        for i in 0..len {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            let el = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            rt.push_root(el);
            let found = match rt.call_value(
                realm,
                cb,
                JsValue::UNDEFINED,
                &[el, JsValue::from_int32(i as i32), this],
            ) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            if rt.is_truthy(found) {
                rt.pop_roots(root);
                return Ok(JsValue::from_int32(i as i32));
            }
        }
        rt.pop_roots(root);
        return Ok(JsValue::from_int32(-1));
    }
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
    let mut work = 0usize;
    for (i, el) in els.into_iter().enumerate() {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root_mark);
            return Err(e);
        }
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
    let mut work = 0usize;
    for (i, el) in els.into_iter().enumerate() {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root_mark);
            return Err(e);
        }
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
    if this.as_array().is_none() {
        let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        let this_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
        if !cb.is_function() {
            return Err(VmError::TypeError(
                "findLast callback must be a function".into(),
            ));
        }
        let root = rt.push_root(this);
        rt.push_root(cb);
        rt.push_root(this_arg);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let mut i = len;
        let mut work = 0usize;
        while i > 0 {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            i -= 1;
            let el = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            rt.push_root(el);
            let found = match rt.call_value(
                realm,
                cb,
                this_arg,
                &[el, JsValue::from_int32(i as i32), this],
            ) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            if rt.is_truthy(found) {
                rt.pop_roots(root);
                return Ok(el);
            }
        }
        rt.pop_roots(root);
        return Ok(JsValue::UNDEFINED);
    }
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
    let mut work = 0usize;
    for (i, el) in els.into_iter().enumerate().rev() {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root_mark);
            return Err(e);
        }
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
    if this.as_array().is_none() {
        let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        let this_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
        if !cb.is_function() {
            return Err(VmError::TypeError(
                "findLastIndex callback must be a function".into(),
            ));
        }
        let root = rt.push_root(this);
        rt.push_root(cb);
        rt.push_root(this_arg);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let mut i = len;
        let mut work = 0usize;
        while i > 0 {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            i -= 1;
            let el = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            rt.push_root(el);
            let found = match rt.call_value(
                realm,
                cb,
                this_arg,
                &[el, JsValue::from_int32(i as i32), this],
            ) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            if rt.is_truthy(found) {
                rt.pop_roots(root);
                return Ok(JsValue::from_int32(i as i32));
            }
        }
        rt.pop_roots(root);
        return Ok(JsValue::from_int32(-1));
    }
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
    let mut work = 0usize;
    for (i, el) in els.into_iter().enumerate().rev() {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root_mark);
            return Err(e);
        }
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
    let mut work = 0usize;
    for &v in &els {
        rt.work_step(&mut work)?;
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
    let mut work = 0usize;
    for &v in &els {
        rt.work_step(&mut work)?;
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
    let mut work = 0usize;
    for &v in &els {
        rt.work_step(&mut work)?;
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
    if this.as_array().is_none() {
        let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        if !cb.is_function() {
            return Err(VmError::TypeError(
                "every callback must be a function".into(),
            ));
        }
        let root = rt.push_root(this);
        rt.push_root(cb);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let mut work = 0usize;
        for i in 0..len {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            let el = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            rt.push_root(el);
            let ok = match rt.call_value(
                realm,
                cb,
                JsValue::UNDEFINED,
                &[el, JsValue::from_int32(i as i32), this],
            ) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            if !rt.is_truthy(ok) {
                rt.pop_roots(root);
                return Ok(JsValue::FALSE);
            }
        }
        rt.pop_roots(root);
        return Ok(JsValue::TRUE);
    }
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
    let mut work = 0usize;
    for (i, el) in els.into_iter().enumerate() {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root_mark);
            return Err(e);
        }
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
    if this.as_array().is_none() {
        let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        if !cb.is_function() {
            return Err(VmError::TypeError(
                "some callback must be a function".into(),
            ));
        }
        let root = rt.push_root(this);
        rt.push_root(cb);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let mut work = 0usize;
        for i in 0..len {
            if let Err(e) = rt.work_step(&mut work) {
                rt.pop_roots(root);
                return Err(e);
            }
            let el = match array_like_get(rt, realm, this, i) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            rt.push_root(el);
            let ok = match rt.call_value(
                realm,
                cb,
                JsValue::UNDEFINED,
                &[el, JsValue::from_int32(i as i32), this],
            ) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            if rt.is_truthy(ok) {
                rt.pop_roots(root);
                return Ok(JsValue::TRUE);
            }
        }
        rt.pop_roots(root);
        return Ok(JsValue::FALSE);
    }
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
    let mut work = 0usize;
    for (i, el) in els.into_iter().enumerate() {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root_mark);
            return Err(e);
        }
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
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if this.as_array().is_none() {
        let root = rt.push_root(this);
        let len = match array_like_len(rt, realm, this) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        let raw = args
            .first()
            .map(|v| v.to_number_lossy() as i64)
            .unwrap_or(0);
        let idx = if raw < 0 { len as i64 + raw } else { raw };
        if idx < 0 || idx >= len as i64 {
            rt.pop_roots(root);
            return Ok(JsValue::UNDEFINED);
        }
        let val = array_like_get(rt, realm, this, idx as usize);
        rt.pop_roots(root);
        return val;
    }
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

fn proto_copy_within(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target_arg = args
        .first()
        .map(|v| v.to_number_lossy() as i64)
        .unwrap_or(0);
    let start_arg = args.get(1).map(|v| v.to_number_lossy() as i64).unwrap_or(0);
    let end_arg = args
        .get(2)
        .filter(|v| !v.is_undefined())
        .map(|v| v.to_number_lossy() as i64);

    if let Some(id) = this.as_array() {
        ensure_mutable_array(rt, id)?;
        let els = &rt.heap.arrays.get(id.0).elements;
        let len = els.len();
        let target = normalize_index(target_arg, len);
        let start = normalize_index(start_arg, len);
        let end = end_arg.map(|v| normalize_index(v, len)).unwrap_or(len);
        let count = end.saturating_sub(start).min(len.saturating_sub(target));
        if count == 0 {
            return Ok(this);
        }
        let tmp = els[start..start + count].to_vec();
        let mut work = 0usize;
        for &v in &tmp {
            rt.work_step(&mut work)?;
            rt.heap.write_barrier(v);
        }
        for (j, v) in tmp.into_iter().enumerate() {
            rt.work_step(&mut work)?;
            rt.heap.arrays.get_mut(id.0).elements[target + j] = v;
        }
        return Ok(this);
    }

    let root = rt.push_root(this);
    let len = match array_like_len(rt, realm, this) {
        Ok(v) => v,
        Err(e) => {
            rt.pop_roots(root);
            return Err(e);
        }
    };
    let target = normalize_index(target_arg, len);
    let start = normalize_index(start_arg, len);
    let end = end_arg.map(|v| normalize_index(v, len)).unwrap_or(len);
    let count = end.saturating_sub(start).min(len.saturating_sub(target));
    let bytes = match check_array_len(count, "Invalid array length") {
        Ok(b) => b,
        Err(e) => {
            rt.pop_roots(root);
            return Err(e);
        }
    };
    if let Err(e) = rt.ensure_heap_bytes(bytes) {
        rt.pop_roots(root);
        return Err(e);
    }
    let mut tmp = Vec::new();
    if tmp.try_reserve_exact(count).is_err() {
        rt.pop_roots(root);
        return Err(VmError::OutOfMemory);
    }
    let mut work = 0usize;
    for i in 0..count {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(e);
        }
        let v = match array_like_get(rt, realm, this, start + i) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        rt.push_root(v);
        tmp.push(v);
    }
    for (j, &v) in tmp.iter().enumerate() {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(e);
        }
        if let Err(e) = array_like_set(rt, realm, this, target + j, v) {
            rt.pop_roots(root);
            return Err(e);
        }
    }
    rt.pop_roots(root);
    Ok(this)
}

#[derive(Clone, Copy)]
enum ArrayIterKind {
    Keys,
    Values,
    Entries,
}

impl ArrayIterKind {
    fn code(self) -> i32 {
        match self {
            Self::Keys => 0,
            Self::Values => 1,
            Self::Entries => 2,
        }
    }
    fn from_code(code: i32) -> Self {
        match code {
            0 => Self::Keys,
            2 => Self::Entries,
            _ => Self::Values,
        }
    }
}

fn make_array_iterator(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    kind: ArrayIterKind,
) -> Result<JsValue, VmError> {
    let proto = rt.realms[realm.0 as usize].object_proto;
    let root = rt.push_root(this);
    let iter_obj = rt.heap.alloc_object(Some(proto));
    let target_atom = rt.atoms.intern("__iter_target");
    let idx_atom = rt.atoms.intern("__idx");
    let kind_atom = rt.atoms.intern("__iter_kind");
    rt.heap.set_own_property(iter_obj, target_atom, this);
    rt.heap
        .set_own_property(iter_obj, idx_atom, JsValue::from_int32(0));
    rt.heap
        .set_own_property(iter_obj, kind_atom, JsValue::from_int32(kind.code()));
    define_method(rt, iter_obj, "next", array_iter_next);
    let self_fn = rt
        .heap
        .register_native_fn(AtomId::ITERATOR, array_iter_self);
    rt.heap.set_own_property_with_flags(
        iter_obj,
        crate::arena::SymbolId::ITERATOR.into(),
        JsValue::from_native_fn(self_fn),
        PropertyFlags::BUILTIN_METHOD,
    );
    rt.pop_roots(root);
    Ok(JsValue::from_object(iter_obj))
}

fn array_iter_self(
    _rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(this)
}

fn proto_array_iterator(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    make_array_iterator(rt, realm, this, ArrayIterKind::Values)
}

fn proto_keys(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    make_array_iterator(rt, realm, this, ArrayIterKind::Keys)
}

fn proto_values(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    make_array_iterator(rt, realm, this, ArrayIterKind::Values)
}

fn proto_entries(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    make_array_iterator(rt, realm, this, ArrayIterKind::Entries)
}

fn proto_to_locale_string(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    proto_join(rt, realm, this, &[])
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
    let target_atom = rt.atoms.intern("__iter_target");
    let idx_atom = rt.atoms.intern("__idx");
    let kind_atom = rt.atoms.intern("__iter_kind");
    let target = rt.heap.get_property(iter_id, target_atom);
    let idx = rt
        .heap
        .get_property(iter_id, idx_atom)
        .as_int32()
        .unwrap_or(0)
        .max(0) as usize;
    let kind = ArrayIterKind::from_code(
        rt.heap
            .get_property(iter_id, kind_atom)
            .as_int32()
            .unwrap_or(1),
    );
    let root = rt.push_root(target);
    let len = if let Some(arr_id) = target.as_array() {
        rt.heap.arrays.get(arr_id.0).elements.len()
    } else if let Some(obj_id) = target.as_object() {
        match rt.get_object_prop_with_getter(realm, obj_id, AtomId::LENGTH.into()) {
            Ok(v) => to_length(v.to_number_lossy()),
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        }
    } else if target.is_host_object() {
        match host_prop_get(rt, realm, target, AtomId::LENGTH) {
            Ok(Some(v)) => to_length(v.to_number_lossy()),
            Ok(None) => 0,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        }
    } else {
        0
    };
    let proto = rt.realms[realm.0 as usize].object_proto;
    if idx >= len {
        let res = rt.heap.alloc_object(Some(proto));
        rt.heap
            .set_own_property(res, AtomId::VALUE, JsValue::UNDEFINED);
        rt.heap.set_own_property(res, AtomId::DONE, JsValue::TRUE);
        rt.pop_roots(root);
        return Ok(JsValue::from_object(res));
    }
    let value_val = match kind {
        ArrayIterKind::Keys => JsValue::from_int32(idx as i32),
        ArrayIterKind::Values | ArrayIterKind::Entries => {
            match array_like_get(rt, realm, target, idx) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            }
        }
    };
    rt.push_root(value_val);
    let step_val = match kind {
        ArrayIterKind::Keys | ArrayIterKind::Values => value_val,
        ArrayIterKind::Entries => {
            let arr = rt
                .heap
                .alloc_array(vec![JsValue::from_int32(idx as i32), value_val]);
            JsValue::from_array(arr)
        }
    };
    rt.push_root(step_val);
    rt.heap
        .set_own_property(iter_id, idx_atom, JsValue::from_int32((idx + 1) as i32));
    let res = rt.heap.alloc_object(Some(proto));
    rt.heap.set_own_property(res, AtomId::VALUE, step_val);
    rt.heap.set_own_property(res, AtomId::DONE, JsValue::FALSE);
    rt.pop_roots(root);
    Ok(JsValue::from_object(res))
}
