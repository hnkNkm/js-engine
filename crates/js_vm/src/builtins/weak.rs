use js_common::AtomId;

use crate::arena::{RealmId, SymbolId};
use crate::builtins::{define_method, define_method_with_length};
use crate::embedder::VmError;
use crate::heap::{
    ExoticData, FinalizationRegistration, FinalizationRegistryRecord, ObjectRecord, WeakKey,
};
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let (obj_proto, wm_proto, ws_proto, wr_proto, fr_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (
            r.object_proto,
            r.weak_map_proto,
            r.weak_set_proto,
            r.weak_ref_proto,
            r.finalization_registry_proto,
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

    // FinalizationRegistry
    define_method_with_length(rt, fr_proto, "register", fr_register, 2);
    define_method_with_length(rt, fr_proto, "unregister", fr_unregister, 1);
    let fr_tag = rt.alloc_string_value("FinalizationRegistry");
    rt.heap.set_own_property_with_flags(
        fr_proto,
        SymbolId::TO_STRING_TAG.into(),
        fr_tag,
        PropertyFlags(PropertyFlags::CONFIGURABLE),
    );
    let fr_atom = rt.intern("FinalizationRegistry");
    let fr_ctor = rt
        .heap
        .register_native_ctor(fr_atom, ctor_finalization_registry);
    let fr_ctor_val = JsValue::from_native_fn(fr_ctor);
    let fr_backing = rt.heap.ensure_native_backing_object(fr_ctor, obj_proto);
    rt.heap.set_own_property_with_flags(
        fr_backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(fr_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.set_global(realm, fr_atom, fr_ctor_val);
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
            let outcome = (|| -> Result<(), VmError> {
                let set_atom = rt.intern("set");
                let adder = rt.get_value_prop_with_getter_key(realm, wm_val, set_atom.into())?;
                if !rt.is_callable_value(adder) {
                    return Err(VmError::TypeError(
                        "WeakMap.prototype.set is not callable".into(),
                    ));
                }
                rt.push_root(adder);
                let iter = rt.create_iterator(realm, init)?;
                rt.push_root(iter);
                let zero = rt.intern("0");
                let one = rt.intern("1");
                let mut work = 0usize;
                loop {
                    rt.work_step(&mut work)?;
                    let (item, done) = rt.iterator_next(realm, iter)?;
                    if done {
                        return Ok(());
                    }
                    if !Runtime::is_object_like(item) {
                        let _ = rt.close_iterator(realm, iter);
                        return Err(VmError::TypeError(
                            "WeakMap key/value pair must be an object".into(),
                        ));
                    }
                    let item_root = rt.push_root(item);
                    let key = match rt.get_value_prop_with_getter_key(realm, item, zero.into()) {
                        Ok(key) => key,
                        Err(err) => {
                            rt.pop_roots(item_root);
                            let _ = rt.close_iterator(realm, iter);
                            return Err(err);
                        }
                    };
                    rt.push_root(key);
                    let value = match rt.get_value_prop_with_getter_key(realm, item, one.into()) {
                        Ok(value) => value,
                        Err(err) => {
                            rt.pop_roots(item_root);
                            let _ = rt.close_iterator(realm, iter);
                            return Err(err);
                        }
                    };
                    rt.push_root(value);
                    let call_result = rt.call_value(realm, adder, wm_val, &[key, value]);
                    rt.pop_roots(item_root);
                    if let Err(err) = call_result {
                        let _ = rt.close_iterator(realm, iter);
                        return Err(err);
                    }
                }
            })();
            rt.pop_roots(root);
            outcome?;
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
            let outcome = (|| -> Result<(), VmError> {
                let add_atom = rt.intern("add");
                let adder = rt.get_value_prop_with_getter_key(realm, ws_val, add_atom.into())?;
                if !rt.is_callable_value(adder) {
                    return Err(VmError::TypeError(
                        "WeakSet.prototype.add is not callable".into(),
                    ));
                }
                rt.push_root(adder);
                let iter = rt.create_iterator(realm, init)?;
                rt.push_root(iter);
                let mut work = 0usize;
                loop {
                    rt.work_step(&mut work)?;
                    let (item, done) = rt.iterator_next(realm, iter)?;
                    if done {
                        return Ok(());
                    }
                    let item_root = rt.push_root(item);
                    let call_result = rt.call_value(realm, adder, ws_val, &[item]);
                    rt.pop_roots(item_root);
                    if let Err(err) = call_result {
                        let _ = rt.close_iterator(realm, iter);
                        return Err(err);
                    }
                }
            })();
            rt.pop_roots(root);
            outcome?;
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

fn fr_exotic(rt: &Runtime, this: JsValue) -> Result<u32, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "FinalizationRegistry method called on non-FinalizationRegistry".into(),
        ));
    };
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex != ObjectRecord::NO_EXOTIC
        && matches!(rt.heap.exotics.get(ex), ExoticData::FinalizationRegistry(_))
    {
        Ok(ex)
    } else {
        Err(VmError::TypeError(
            "FinalizationRegistry method called on non-FinalizationRegistry".into(),
        ))
    }
}

fn ctor_finalization_registry(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if !rt.is_native_construct_call() {
        return Err(VmError::TypeError(
            "Constructor FinalizationRegistry requires 'new'".into(),
        ));
    }
    let cleanup_callback = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !rt.is_callable_value(cleanup_callback) {
        return Err(VmError::TypeError(
            "FinalizationRegistry cleanupCallback must be callable".into(),
        ));
    }
    let proto = rt.realms[realm.0 as usize].finalization_registry_proto;
    let obj = rt.heap.alloc_object_with_exotic(
        Some(proto),
        ExoticData::FinalizationRegistry(FinalizationRegistryRecord {
            cleanup_callback,
            realm,
            registrations: Vec::new(),
        }),
    );
    Ok(JsValue::from_object(obj))
}

fn fr_register(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = fr_exotic(rt, this)?;
    let target_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let held_value = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let target = WeakKey::from_value(&rt.heap, target_val).ok_or_else(|| {
        VmError::TypeError(
            "FinalizationRegistry target must be an object or non-registered symbol".into(),
        )
    })?;
    if held_value == target.to_value() {
        return Err(VmError::TypeError(
            "FinalizationRegistry heldValue must not be the target".into(),
        ));
    }
    let unregister_token = match args.get(2).copied() {
        Some(v) if !v.is_undefined() => {
            Some(WeakKey::from_value(&rt.heap, v).ok_or_else(|| {
                VmError::TypeError(
                "FinalizationRegistry unregisterToken must be an object or non-registered symbol"
                    .into(),
            )
            })?)
        }
        _ => None,
    };
    rt.heap.write_barrier(held_value);
    if let ExoticData::FinalizationRegistry(reg) = rt.heap.exotics.get_mut(ex) {
        reg.registrations.push(FinalizationRegistration {
            target,
            held_value,
            unregister_token,
        });
    }
    Ok(JsValue::UNDEFINED)
}

fn fr_unregister(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ex = fr_exotic(rt, this)?;
    let Some(token_val) = args.first().copied() else {
        return Ok(JsValue::FALSE);
    };
    let Some(token) = WeakKey::from_value(&rt.heap, token_val) else {
        return Ok(JsValue::FALSE);
    };
    let removed = if let ExoticData::FinalizationRegistry(reg) = rt.heap.exotics.get_mut(ex) {
        let before = reg.registrations.len();
        reg.registrations
            .retain(|registration| registration.unregister_token != Some(token));
        reg.registrations.len() != before
    } else {
        false
    };
    Ok(JsValue::from_bool(removed))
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
