use js_common::AtomId;

use crate::arena::{ObjectId, RealmId, SymbolId};
use crate::builtins::define_method;
use crate::embedder::VmError;
use crate::heap::{ExoticData, ObjectRecord};
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

#[derive(Clone, Debug, Default)]
pub struct MapRecord {
    pub entries: Vec<(JsValue, JsValue)>,
}

#[derive(Clone, Debug, Default)]
pub struct SetRecord {
    pub values: Vec<JsValue>,
}

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let (obj_proto, map_proto, set_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (r.object_proto, r.map_proto, r.set_proto)
    };

    // Map
    define_method(rt, map_proto, "set", map_set);
    define_method(rt, map_proto, "get", map_get);
    define_method(rt, map_proto, "has", map_has);
    define_method(rt, map_proto, "delete", map_delete);
    define_method(rt, map_proto, "clear", map_clear);
    define_method(rt, map_proto, "keys", map_keys);
    define_method(rt, map_proto, "values", map_values);
    define_method(rt, map_proto, "entries", map_entries);
    define_method(rt, map_proto, "forEach", map_for_each);
    let map_size_get = rt.heap.register_native_fn(AtomId::SIZE, map_size);
    rt.heap.define_accessor(
        map_proto,
        AtomId::SIZE.into(),
        Some(JsValue::from_native_fn(map_size_get)),
        None,
    );
    let map_iter_fn = rt.heap.register_native_fn(AtomId::ITERATOR, map_entries);
    rt.heap.set_own_property_with_flags(
        map_proto,
        SymbolId::ITERATOR.into(),
        JsValue::from_native_fn(map_iter_fn),
        PropertyFlags::BUILTIN_METHOD,
    );
    let map_ctor = rt.heap.register_native_ctor(AtomId::MAP, ctor_map);
    let map_ctor_val = JsValue::from_native_fn(map_ctor);
    let map_backing = rt.heap.ensure_native_backing_object(map_ctor, obj_proto);
    rt.heap.set_own_property_with_flags(
        map_backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(map_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    define_method(rt, map_backing, "groupBy", map_group_by);
    rt.set_global(realm, AtomId::MAP, map_ctor_val);

    // Set
    define_method(rt, set_proto, "add", set_add);
    define_method(rt, set_proto, "has", set_has);
    define_method(rt, set_proto, "delete", set_delete);
    define_method(rt, set_proto, "clear", set_clear);
    define_method(rt, set_proto, "values", set_values);
    define_method(rt, set_proto, "keys", set_values);
    define_method(rt, set_proto, "entries", set_entries);
    define_method(rt, set_proto, "forEach", set_for_each);
    define_method(rt, set_proto, "union", set_union);
    define_method(rt, set_proto, "intersection", set_intersection);
    define_method(rt, set_proto, "difference", set_difference);
    define_method(
        rt,
        set_proto,
        "symmetricDifference",
        set_symmetric_difference,
    );
    define_method(rt, set_proto, "isSubsetOf", set_is_subset_of);
    define_method(rt, set_proto, "isSupersetOf", set_is_superset_of);
    define_method(rt, set_proto, "isDisjointFrom", set_is_disjoint_from);
    let set_size_get = rt.heap.register_native_fn(AtomId::SIZE, set_size);
    rt.heap.define_accessor(
        set_proto,
        AtomId::SIZE.into(),
        Some(JsValue::from_native_fn(set_size_get)),
        None,
    );
    let set_iter_fn = rt.heap.register_native_fn(AtomId::ITERATOR, set_values);
    rt.heap.set_own_property_with_flags(
        set_proto,
        SymbolId::ITERATOR.into(),
        JsValue::from_native_fn(set_iter_fn),
        PropertyFlags::BUILTIN_METHOD,
    );
    let set_ctor = rt.heap.register_native_ctor(AtomId::SET, ctor_set);
    let set_ctor_val = JsValue::from_native_fn(set_ctor);
    let set_backing = rt.heap.ensure_native_backing_object(set_ctor, obj_proto);
    rt.heap.set_own_property_with_flags(
        set_backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(set_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.set_global(realm, AtomId::SET, set_ctor_val);
}

#[inline]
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

fn map_exotic_id(rt: &Runtime, val: JsValue) -> Option<u32> {
    let obj_id = val.as_object()?;
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex != ObjectRecord::NO_EXOTIC && matches!(rt.heap.exotics.get(ex), ExoticData::Map(_)) {
        Some(ex)
    } else {
        None
    }
}

fn set_exotic_id(rt: &Runtime, val: JsValue) -> Option<u32> {
    let obj_id = val.as_object()?;
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex != ObjectRecord::NO_EXOTIC && matches!(rt.heap.exotics.get(ex), ExoticData::Set(_)) {
        Some(ex)
    } else {
        None
    }
}

fn ctor_map(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let proto = rt.realms[realm.0 as usize].map_proto;
    let obj = rt
        .heap
        .alloc_object_with_exotic(Some(proto), ExoticData::Map(MapRecord::default()));
    let map_val = JsValue::from_object(obj);
    if let Some(&init) = args.first() {
        if !init.is_nullish() {
            let root = rt.push_root(map_val);
            let pairs = match rt.collect_iterable(realm, init) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            for &p in &pairs {
                rt.push_root(p);
            }
            let mut work = 0usize;
            for p in pairs {
                if let Err(e) = rt.work_step(&mut work) {
                    rt.pop_roots(root);
                    return Err(e);
                }
                if let Some(pair_arr) = p.as_array() {
                    let els = rt.heap.arrays.get(pair_arr.0).elements.clone();
                    let k = els.first().copied().unwrap_or(JsValue::UNDEFINED);
                    let v = els.get(1).copied().unwrap_or(JsValue::UNDEFINED);
                    if let Err(e) = map_set(rt, realm, map_val, &[k, v]) {
                        rt.pop_roots(root);
                        return Err(e);
                    }
                }
            }
            rt.pop_roots(root);
        }
    }
    Ok(map_val)
}

fn map_set(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = map_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Map.set called on non-Map".into()))?;
    let k = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let v = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let entries = match rt.heap.exotics.get(ex) {
        ExoticData::Map(m) => m.entries.clone(),
        _ => unreachable!(),
    };
    let found = entries
        .iter()
        .position(|(ek, _)| same_value_zero(rt, *ek, k));
    if let ExoticData::Map(m) = rt.heap.exotics.get_mut(ex) {
        if let Some(i) = found {
            m.entries[i].1 = v;
        } else {
            m.entries.push((k, v));
        }
    }
    rt.heap.write_barrier(k);
    rt.heap.write_barrier(v);
    Ok(this)
}

fn map_get(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = map_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Map.get called on non-Map".into()))?;
    let k = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let entries = match rt.heap.exotics.get(ex) {
        ExoticData::Map(m) => m.entries.clone(),
        _ => unreachable!(),
    };
    for (ek, ev) in entries {
        if same_value_zero(rt, ek, k) {
            return Ok(ev);
        }
    }
    Ok(JsValue::UNDEFINED)
}

fn map_has(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = map_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Map.has called on non-Map".into()))?;
    let k = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let entries = match rt.heap.exotics.get(ex) {
        ExoticData::Map(m) => m.entries.clone(),
        _ => unreachable!(),
    };
    Ok(JsValue::from_bool(
        entries.iter().any(|(ek, _)| same_value_zero(rt, *ek, k)),
    ))
}

fn map_delete(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = map_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Map.delete called on non-Map".into()))?;
    let k = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let entries = match rt.heap.exotics.get(ex) {
        ExoticData::Map(m) => m.entries.clone(),
        _ => unreachable!(),
    };
    if let Some(i) = entries
        .iter()
        .position(|(ek, _)| same_value_zero(rt, *ek, k))
    {
        if let ExoticData::Map(m) = rt.heap.exotics.get_mut(ex) {
            m.entries.remove(i);
        }
        Ok(JsValue::TRUE)
    } else {
        Ok(JsValue::FALSE)
    }
}

fn map_clear(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = map_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Map.clear called on non-Map".into()))?;
    if let ExoticData::Map(m) = rt.heap.exotics.get_mut(ex) {
        m.entries.clear();
    }
    Ok(JsValue::UNDEFINED)
}

fn map_size(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = map_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Map.size called on non-Map".into()))?;
    let len = match rt.heap.exotics.get(ex) {
        ExoticData::Map(m) => m.entries.len(),
        _ => 0,
    };
    Ok(JsValue::from_int32(len as i32))
}

fn make_array_iter(rt: &mut Runtime, realm: RealmId, items: Vec<JsValue>) -> ObjectId {
    let arr = rt.heap.alloc_array(items);
    let proto = rt.realms[realm.0 as usize].object_proto;
    let iter = rt.heap.alloc_object(Some(proto));
    rt.heap
        .set_own_property(iter, AtomId::VALUE, JsValue::from_array(arr));
    let idx_atom = rt.atoms.intern("__idx");
    rt.heap
        .set_own_property(iter, idx_atom, JsValue::from_int32(0));
    define_method(rt, iter, "next", iter_next_impl);
    let iter_fn = rt.heap.register_native_fn(AtomId::ITERATOR, iter_self);
    rt.heap.set_own_property_with_flags(
        iter,
        SymbolId::ITERATOR.into(),
        JsValue::from_native_fn(iter_fn),
        PropertyFlags::BUILTIN_METHOD,
    );
    iter
}

fn iter_self(
    _rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(this)
}

fn iter_next_impl(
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

fn map_keys(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = map_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Map.keys called on non-Map".into()))?;
    let keys = match rt.heap.exotics.get(ex) {
        ExoticData::Map(m) => m.entries.iter().map(|(k, _)| *k).collect(),
        _ => Vec::new(),
    };
    Ok(JsValue::from_object(make_array_iter(rt, realm, keys)))
}

fn map_values(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = map_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Map.values called on non-Map".into()))?;
    let vals = match rt.heap.exotics.get(ex) {
        ExoticData::Map(m) => m.entries.iter().map(|(_, v)| *v).collect(),
        _ => Vec::new(),
    };
    Ok(JsValue::from_object(make_array_iter(rt, realm, vals)))
}

fn map_entries(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = map_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Map.entries called on non-Map".into()))?;
    let raw = match rt.heap.exotics.get(ex) {
        ExoticData::Map(m) => m.entries.clone(),
        _ => Vec::new(),
    };
    let mut pairs = Vec::with_capacity(raw.len());
    let mut work = 0usize;
    for (k, v) in raw {
        rt.work_step(&mut work)?;
        pairs.push(JsValue::from_array(rt.heap.alloc_array(vec![k, v])));
    }
    Ok(JsValue::from_object(make_array_iter(rt, realm, pairs)))
}

fn map_for_each(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = map_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Map.forEach called on non-Map".into()))?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "forEach callback must be a function".into(),
        ));
    }
    let raw = match rt.heap.exotics.get(ex) {
        ExoticData::Map(m) => m.entries.clone(),
        _ => Vec::new(),
    };
    let root = rt.push_root(this);
    rt.push_root(cb);
    let mut work = 0usize;
    for (k, v) in raw {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(e);
        }
        if let Err(e) = rt.call_value(realm, cb, JsValue::UNDEFINED, &[v, k, this]) {
            rt.pop_roots(root);
            return Err(e);
        }
    }
    rt.pop_roots(root);
    Ok(JsValue::UNDEFINED)
}

fn map_group_by(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let iterable = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let cb = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "Map.groupBy callback must be a function".into(),
        ));
    }
    let root = rt.push_root(cb);
    let items = match rt.collect_iterable(realm, iterable) {
        Ok(v) => v,
        Err(e) => {
            rt.pop_roots(root);
            return Err(e);
        }
    };
    for &it in &items {
        rt.push_root(it);
    }
    let proto = rt.realms[realm.0 as usize].map_proto;
    let map_obj = rt
        .heap
        .alloc_object_with_exotic(Some(proto), ExoticData::Map(MapRecord::default()));
    let map_val = JsValue::from_object(map_obj);
    rt.push_root(map_val);
    let ex = rt.heap.objects.get(map_obj.0).exotic;
    let mut work = 0usize;
    for (i, item) in items.into_iter().enumerate() {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(e);
        }
        let key = match rt.call_value(
            realm,
            cb,
            JsValue::UNDEFINED,
            &[item, JsValue::from_int32(i as i32)],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        rt.push_root(key);
        let existing = match rt.heap.exotics.get(ex) {
            ExoticData::Map(m) => m
                .entries
                .iter()
                .find(|(ek, _)| same_value_zero(rt, *ek, key))
                .map(|(_, ev)| *ev),
            _ => None,
        };
        if let Some(arr_val) = existing {
            if let Some(arr_id) = arr_val.as_array() {
                rt.heap.write_barrier(item);
                rt.heap.arrays.get_mut(arr_id.0).elements.push(item);
            }
        } else {
            let arr = rt.heap.alloc_array(vec![item]);
            let arr_val = JsValue::from_array(arr);
            rt.push_root(arr_val);
            if let ExoticData::Map(m) = rt.heap.exotics.get_mut(ex) {
                m.entries.push((key, arr_val));
            }
        }
    }
    rt.pop_roots(root);
    Ok(map_val)
}

fn read_other_set_values(
    rt: &mut Runtime,
    realm: RealmId,
    other: JsValue,
) -> Result<Vec<JsValue>, VmError> {
    if let Some(ex) = set_exotic_id(rt, other) {
        return Ok(match rt.heap.exotics.get(ex) {
            ExoticData::Set(s) => s.values.clone(),
            _ => Vec::new(),
        });
    }
    rt.collect_iterable(realm, other)
}

fn alloc_set_with_values(rt: &mut Runtime, realm: RealmId, vals: Vec<JsValue>) -> JsValue {
    let proto = rt.realms[realm.0 as usize].set_proto;
    let obj = rt
        .heap
        .alloc_object_with_exotic(Some(proto), ExoticData::Set(SetRecord { values: vals }));
    JsValue::from_object(obj)
}

fn set_union(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = set_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Set.union called on non-Set".into()))?;
    let mut out = match rt.heap.exotics.get(ex) {
        ExoticData::Set(s) => s.values.clone(),
        _ => Vec::new(),
    };
    let other = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let root = rt.push_root(this);
    let other_vals = match read_other_set_values(rt, realm, other) {
        Ok(v) => v,
        Err(e) => {
            rt.pop_roots(root);
            return Err(e);
        }
    };
    let mut work = 0usize;
    for v in other_vals {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(e);
        }
        if !out.iter().any(|ev| same_value_zero(rt, *ev, v)) {
            rt.push_root(v);
            out.push(v);
        }
    }
    let res = alloc_set_with_values(rt, realm, out);
    rt.pop_roots(root);
    Ok(res)
}

fn set_intersection(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = set_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Set.intersection called on non-Set".into()))?;
    let self_vals = match rt.heap.exotics.get(ex) {
        ExoticData::Set(s) => s.values.clone(),
        _ => Vec::new(),
    };
    let other = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let root = rt.push_root(this);
    let other_vals = match read_other_set_values(rt, realm, other) {
        Ok(v) => v,
        Err(e) => {
            rt.pop_roots(root);
            return Err(e);
        }
    };
    let mut out = Vec::new();
    let mut work = 0usize;
    for v in self_vals {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(e);
        }
        if other_vals.iter().any(|ov| same_value_zero(rt, *ov, v)) {
            out.push(v);
        }
    }
    let res = alloc_set_with_values(rt, realm, out);
    rt.pop_roots(root);
    Ok(res)
}

fn set_difference(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = set_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Set.difference called on non-Set".into()))?;
    let self_vals = match rt.heap.exotics.get(ex) {
        ExoticData::Set(s) => s.values.clone(),
        _ => Vec::new(),
    };
    let other = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let root = rt.push_root(this);
    let other_vals = match read_other_set_values(rt, realm, other) {
        Ok(v) => v,
        Err(e) => {
            rt.pop_roots(root);
            return Err(e);
        }
    };
    let mut out = Vec::new();
    let mut work = 0usize;
    for v in self_vals {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(e);
        }
        if !other_vals.iter().any(|ov| same_value_zero(rt, *ov, v)) {
            out.push(v);
        }
    }
    let res = alloc_set_with_values(rt, realm, out);
    rt.pop_roots(root);
    Ok(res)
}

fn set_symmetric_difference(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = set_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Set.symmetricDifference called on non-Set".into()))?;
    let self_vals = match rt.heap.exotics.get(ex) {
        ExoticData::Set(s) => s.values.clone(),
        _ => Vec::new(),
    };
    let other = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let root = rt.push_root(this);
    let other_vals = match read_other_set_values(rt, realm, other) {
        Ok(v) => v,
        Err(e) => {
            rt.pop_roots(root);
            return Err(e);
        }
    };
    let mut out = Vec::new();
    let mut work = 0usize;
    for v in &self_vals {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(e);
        }
        if !other_vals.iter().any(|ov| same_value_zero(rt, *ov, *v)) {
            out.push(*v);
        }
    }
    for ov in &other_vals {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(e);
        }
        if !self_vals.iter().any(|v| same_value_zero(rt, *v, *ov))
            && !out.iter().any(|ev| same_value_zero(rt, *ev, *ov))
        {
            out.push(*ov);
        }
    }
    let res = alloc_set_with_values(rt, realm, out);
    rt.pop_roots(root);
    Ok(res)
}

fn set_is_subset_of(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = set_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Set.isSubsetOf called on non-Set".into()))?;
    let self_vals = match rt.heap.exotics.get(ex) {
        ExoticData::Set(s) => s.values.clone(),
        _ => Vec::new(),
    };
    let other = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let other_vals = read_other_set_values(rt, realm, other)?;
    let mut work = 0usize;
    let mut ok = true;
    for v in &self_vals {
        rt.work_step(&mut work)?;
        if !other_vals.iter().any(|ov| same_value_zero(rt, *ov, *v)) {
            ok = false;
            break;
        }
    }
    Ok(JsValue::from_bool(ok))
}

fn set_is_superset_of(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = set_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Set.isSupersetOf called on non-Set".into()))?;
    let self_vals = match rt.heap.exotics.get(ex) {
        ExoticData::Set(s) => s.values.clone(),
        _ => Vec::new(),
    };
    let other = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let other_vals = read_other_set_values(rt, realm, other)?;
    let mut work = 0usize;
    let mut ok = true;
    for ov in &other_vals {
        rt.work_step(&mut work)?;
        if !self_vals.iter().any(|v| same_value_zero(rt, *v, *ov)) {
            ok = false;
            break;
        }
    }
    Ok(JsValue::from_bool(ok))
}

fn set_is_disjoint_from(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = set_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Set.isDisjointFrom called on non-Set".into()))?;
    let self_vals = match rt.heap.exotics.get(ex) {
        ExoticData::Set(s) => s.values.clone(),
        _ => Vec::new(),
    };
    let other = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let other_vals = read_other_set_values(rt, realm, other)?;
    let mut work = 0usize;
    let mut ok = true;
    for v in &self_vals {
        rt.work_step(&mut work)?;
        if other_vals.iter().any(|ov| same_value_zero(rt, *ov, *v)) {
            ok = false;
            break;
        }
    }
    Ok(JsValue::from_bool(ok))
}

fn ctor_set(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let proto = rt.realms[realm.0 as usize].set_proto;
    let obj = rt
        .heap
        .alloc_object_with_exotic(Some(proto), ExoticData::Set(SetRecord::default()));
    let set_val = JsValue::from_object(obj);
    if let Some(&init) = args.first() {
        if !init.is_nullish() {
            let root = rt.push_root(set_val);
            let vals = match rt.collect_iterable(realm, init) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            for &v in &vals {
                rt.push_root(v);
            }
            let mut work = 0usize;
            for v in vals {
                if let Err(e) = rt.work_step(&mut work) {
                    rt.pop_roots(root);
                    return Err(e);
                }
                if let Err(e) = set_add(rt, realm, set_val, &[v]) {
                    rt.pop_roots(root);
                    return Err(e);
                }
            }
            rt.pop_roots(root);
        }
    }
    Ok(set_val)
}

fn set_add(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = set_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Set.add called on non-Set".into()))?;
    let v = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let values = match rt.heap.exotics.get(ex) {
        ExoticData::Set(s) => s.values.clone(),
        _ => unreachable!(),
    };
    if !values.iter().any(|ev| same_value_zero(rt, *ev, v)) {
        if let ExoticData::Set(s) = rt.heap.exotics.get_mut(ex) {
            s.values.push(v);
        }
        rt.heap.write_barrier(v);
    }
    Ok(this)
}

fn set_has(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = set_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Set.has called on non-Set".into()))?;
    let v = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let values = match rt.heap.exotics.get(ex) {
        ExoticData::Set(s) => s.values.clone(),
        _ => unreachable!(),
    };
    Ok(JsValue::from_bool(
        values.iter().any(|ev| same_value_zero(rt, *ev, v)),
    ))
}

fn set_delete(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = set_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Set.delete called on non-Set".into()))?;
    let v = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let values = match rt.heap.exotics.get(ex) {
        ExoticData::Set(s) => s.values.clone(),
        _ => unreachable!(),
    };
    if let Some(i) = values.iter().position(|ev| same_value_zero(rt, *ev, v)) {
        if let ExoticData::Set(s) = rt.heap.exotics.get_mut(ex) {
            s.values.remove(i);
        }
        Ok(JsValue::TRUE)
    } else {
        Ok(JsValue::FALSE)
    }
}

fn set_clear(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = set_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Set.clear called on non-Set".into()))?;
    if let ExoticData::Set(s) = rt.heap.exotics.get_mut(ex) {
        s.values.clear();
    }
    Ok(JsValue::UNDEFINED)
}

fn set_size(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = set_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Set.size called on non-Set".into()))?;
    let len = match rt.heap.exotics.get(ex) {
        ExoticData::Set(s) => s.values.len(),
        _ => 0,
    };
    Ok(JsValue::from_int32(len as i32))
}

fn set_values(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = set_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Set.values called on non-Set".into()))?;
    let vals = match rt.heap.exotics.get(ex) {
        ExoticData::Set(s) => s.values.clone(),
        _ => Vec::new(),
    };
    Ok(JsValue::from_object(make_array_iter(rt, realm, vals)))
}

fn set_entries(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = set_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Set.entries called on non-Set".into()))?;
    let raw = match rt.heap.exotics.get(ex) {
        ExoticData::Set(s) => s.values.clone(),
        _ => Vec::new(),
    };
    let mut pairs = Vec::with_capacity(raw.len());
    let mut work = 0usize;
    for v in raw {
        rt.work_step(&mut work)?;
        pairs.push(JsValue::from_array(rt.heap.alloc_array(vec![v, v])));
    }
    Ok(JsValue::from_object(make_array_iter(rt, realm, pairs)))
}

fn set_for_each(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = set_exotic_id(rt, this)
        .ok_or_else(|| VmError::TypeError("Set.forEach called on non-Set".into()))?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "forEach callback must be a function".into(),
        ));
    }
    let raw = match rt.heap.exotics.get(ex) {
        ExoticData::Set(s) => s.values.clone(),
        _ => Vec::new(),
    };
    let root = rt.push_root(this);
    rt.push_root(cb);
    let mut work = 0usize;
    for v in raw {
        if let Err(e) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(e);
        }
        if let Err(e) = rt.call_value(realm, cb, JsValue::UNDEFINED, &[v, v, this]) {
            rt.pop_roots(root);
            return Err(e);
        }
    }
    rt.pop_roots(root);
    Ok(JsValue::UNDEFINED)
}
