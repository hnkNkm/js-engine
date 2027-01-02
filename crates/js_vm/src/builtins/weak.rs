use js_common::AtomId;

use crate::arena::RealmId;
use crate::builtins::define_method;
use crate::embedder::VmError;
use crate::heap::{ExoticData, ObjectRecord, WeakKey};
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let (obj_proto, wm_proto, ws_proto, wr_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (
            r.object_proto,
            r.weak_map_proto,
            r.weak_set_proto,
            r.weak_ref_proto,
        )
    };

    // WeakMap
    define_method(rt, wm_proto, "get", wm_get);
    define_method(rt, wm_proto, "set", wm_set);
    define_method(rt, wm_proto, "has", wm_has);
    define_method(rt, wm_proto, "delete", wm_delete);
    let wm_atom = rt.intern("WeakMap");
    let wm_ctor = rt.heap.register_native_ctor(wm_atom, ctor_weak_map);
    let wm_backing = rt.heap.ensure_native_backing_object(wm_ctor, obj_proto);
    rt.heap.set_own_property_with_flags(
        wm_backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(wm_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.set_global(realm, wm_atom, JsValue::from_native_fn(wm_ctor));

    // WeakSet
    define_method(rt, ws_proto, "add", ws_add);
    define_method(rt, ws_proto, "has", ws_has);
    define_method(rt, ws_proto, "delete", ws_delete);
    let ws_atom = rt.intern("WeakSet");
    let ws_ctor = rt.heap.register_native_ctor(ws_atom, ctor_weak_set);
    let ws_backing = rt.heap.ensure_native_backing_object(ws_ctor, obj_proto);
    rt.heap.set_own_property_with_flags(
        ws_backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(ws_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.set_global(realm, ws_atom, JsValue::from_native_fn(ws_ctor));

    // WeakRef
    define_method(rt, wr_proto, "deref", wr_deref);
    let wr_atom = rt.intern("WeakRef");
    let wr_ctor = rt.heap.register_native_ctor(wr_atom, ctor_weak_ref);
    let wr_backing = rt.heap.ensure_native_backing_object(wr_ctor, obj_proto);
    rt.heap.set_own_property_with_flags(
        wr_backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(wr_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.set_global(realm, wr_atom, JsValue::from_native_fn(wr_ctor));
}

fn require_weak_key(rt: &Runtime, val: JsValue) -> Result<WeakKey, VmError> {
    WeakKey::from_value(&rt.heap, val)
        .ok_or_else(|| VmError::TypeError("Invalid value used as weak collection key".into()))
}

fn wm_exotic(rt: &Runtime, this: JsValue) -> Result<u32, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "WeakMap method called on non-WeakMap".into(),
        ));
    };
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex != ObjectRecord::NO_EXOTIC && matches!(rt.heap.exotics.get(ex), ExoticData::WeakMap(_)) {
        Ok(ex)
    } else {
        Err(VmError::TypeError(
            "WeakMap method called on non-WeakMap".into(),
        ))
    }
}

fn ws_exotic(rt: &Runtime, this: JsValue) -> Result<u32, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "WeakSet method called on non-WeakSet".into(),
        ));
    };
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex != ObjectRecord::NO_EXOTIC && matches!(rt.heap.exotics.get(ex), ExoticData::WeakSet(_)) {
        Ok(ex)
    } else {
        Err(VmError::TypeError(
            "WeakSet method called on non-WeakSet".into(),
        ))
    }
}

fn ctor_weak_map(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let proto = rt.realms[realm.0 as usize].weak_map_proto;
    let obj = rt
        .heap
        .alloc_object_with_exotic(Some(proto), ExoticData::WeakMap(Vec::new()));
    let wm_val = JsValue::from_object(obj);
    if let Some(&init) = args.first() {
        if !init.is_nullish() {
            let root = rt.push_root(wm_val);
            let items = match rt.collect_iterable(realm, init) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            for &it in &items {
                rt.push_root(it);
            }
            let mut work = 0usize;
            for item in items {
                if let Err(e) = rt.work_step(&mut work) {
                    rt.pop_roots(root);
                    return Err(e);
                }
                if let Some(pair) = item.as_array() {
                    let els = rt.heap.arrays.get(pair.0).elements.clone();
                    let k = els.first().copied().unwrap_or(JsValue::UNDEFINED);
                    let v = els.get(1).copied().unwrap_or(JsValue::UNDEFINED);
                    if let Err(e) = wm_set(rt, realm, wm_val, &[k, v]) {
                        rt.pop_roots(root);
                        return Err(e);
                    }
                }
            }
            rt.pop_roots(root);
        }
    }
    Ok(wm_val)
}

fn wm_get(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = wm_exotic(rt, this)?;
    let Some(key) = args
        .first()
        .copied()
        .and_then(|v| WeakKey::from_value(&rt.heap, v))
    else {
        return Ok(JsValue::UNDEFINED);
    };
    if let ExoticData::WeakMap(entries) = rt.heap.exotics.get(ex) {
        for &(ek, ev) in entries {
            if ek == key {
                return Ok(ev);
            }
        }
    }
    Ok(JsValue::UNDEFINED)
}

fn wm_set(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = wm_exotic(rt, this)?;
    let key = require_weak_key(rt, args.first().copied().unwrap_or(JsValue::UNDEFINED))?;
    let val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    rt.heap.write_barrier(val);
    if let ExoticData::WeakMap(entries) = rt.heap.exotics.get_mut(ex) {
        if let Some(entry) = entries.iter_mut().find(|(ek, _)| *ek == key) {
            entry.1 = val;
        } else {
            entries.push((key, val));
        }
    }
    Ok(this)
}

fn wm_has(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = wm_exotic(rt, this)?;
    let Some(key) = args
        .first()
        .copied()
        .and_then(|v| WeakKey::from_value(&rt.heap, v))
    else {
        return Ok(JsValue::FALSE);
    };
    let found = match rt.heap.exotics.get(ex) {
        ExoticData::WeakMap(entries) => entries.iter().any(|&(ek, _)| ek == key),
        _ => false,
    };
    Ok(JsValue::from_bool(found))
}

fn wm_delete(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = wm_exotic(rt, this)?;
    let Some(key) = args
        .first()
        .copied()
        .and_then(|v| WeakKey::from_value(&rt.heap, v))
    else {
        return Ok(JsValue::FALSE);
    };
    let removed = match rt.heap.exotics.get_mut(ex) {
        ExoticData::WeakMap(entries) => {
            if let Some(i) = entries.iter().position(|&(ek, _)| ek == key) {
                entries.remove(i);
                true
            } else {
                false
            }
        }
        _ => false,
    };
    Ok(JsValue::from_bool(removed))
}

fn ctor_weak_set(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let proto = rt.realms[realm.0 as usize].weak_set_proto;
    let obj = rt
        .heap
        .alloc_object_with_exotic(Some(proto), ExoticData::WeakSet(Vec::new()));
    let ws_val = JsValue::from_object(obj);
    if let Some(&init) = args.first() {
        if !init.is_nullish() {
            let root = rt.push_root(ws_val);
            let items = match rt.collect_iterable(realm, init) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root);
                    return Err(e);
                }
            };
            for &it in &items {
                rt.push_root(it);
            }
            let mut work = 0usize;
            for item in items {
                if let Err(e) = rt.work_step(&mut work) {
                    rt.pop_roots(root);
                    return Err(e);
                }
                if let Err(e) = ws_add(rt, realm, ws_val, &[item]) {
                    rt.pop_roots(root);
                    return Err(e);
                }
            }
            rt.pop_roots(root);
        }
    }
    Ok(ws_val)
}

fn ws_add(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = ws_exotic(rt, this)?;
    let key = require_weak_key(rt, args.first().copied().unwrap_or(JsValue::UNDEFINED))?;
    if let ExoticData::WeakSet(keys) = rt.heap.exotics.get_mut(ex) {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    Ok(this)
}

fn ws_has(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = ws_exotic(rt, this)?;
    let Some(key) = args
        .first()
        .copied()
        .and_then(|v| WeakKey::from_value(&rt.heap, v))
    else {
        return Ok(JsValue::FALSE);
    };
    let found = match rt.heap.exotics.get(ex) {
        ExoticData::WeakSet(keys) => keys.contains(&key),
        _ => false,
    };
    Ok(JsValue::from_bool(found))
}

fn ws_delete(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = ws_exotic(rt, this)?;
    let Some(key) = args
        .first()
        .copied()
        .and_then(|v| WeakKey::from_value(&rt.heap, v))
    else {
        return Ok(JsValue::FALSE);
    };
    let removed = match rt.heap.exotics.get_mut(ex) {
        ExoticData::WeakSet(keys) => {
            if let Some(i) = keys.iter().position(|&k| k == key) {
                keys.remove(i);
                true
            } else {
                false
            }
        }
        _ => false,
    };
    Ok(JsValue::from_bool(removed))
}

fn ctor_weak_ref(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_weak_key(rt, args.first().copied().unwrap_or(JsValue::UNDEFINED))?;
    let proto = rt.realms[realm.0 as usize].weak_ref_proto;
    let obj = rt
        .heap
        .alloc_object_with_exotic(Some(proto), ExoticData::WeakRef(Some(target)));
    Ok(JsValue::from_object(obj))
}

fn wr_deref(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "WeakRef.prototype.deref called on non-WeakRef".into(),
        ));
    };
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex == ObjectRecord::NO_EXOTIC {
        return Err(VmError::TypeError(
            "WeakRef.prototype.deref called on non-WeakRef".into(),
        ));
    }
    match *rt.heap.exotics.get(ex) {
        ExoticData::WeakRef(Some(target)) => Ok(target.to_value()),
        ExoticData::WeakRef(None) => Ok(JsValue::UNDEFINED),
        _ => Err(VmError::TypeError(
            "WeakRef.prototype.deref called on non-WeakRef".into(),
        )),
    }
}
