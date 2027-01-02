use js_common::AtomId;

use crate::arena::{ObjectId, RealmId};
use crate::builtins::define_method;
use crate::embedder::VmError;
use crate::heap::{ExoticData, ObjectRecord};
use crate::shape::{PropKey, PropertyFlags};
use crate::value::JsValue;
use crate::vm::Runtime;

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let obj_proto = rt.realms[realm.0 as usize].object_proto;

    // Proxy
    let proxy_atom = rt.intern("Proxy");
    let proxy_ctor = rt.heap.register_native_ctor(proxy_atom, ctor_proxy);
    let proxy_backing = rt.heap.ensure_native_backing_object(proxy_ctor, obj_proto);
    define_method(rt, proxy_backing, "revocable", proxy_revocable);
    rt.set_global(realm, proxy_atom, JsValue::from_native_fn(proxy_ctor));

    // Reflect
    let reflect_obj = rt.heap.alloc_object(Some(obj_proto));
    define_method(rt, reflect_obj, "get", reflect_get);
    define_method(rt, reflect_obj, "set", reflect_set);
    define_method(rt, reflect_obj, "has", reflect_has);
    define_method(rt, reflect_obj, "deleteProperty", reflect_delete_property);
    define_method(rt, reflect_obj, "ownKeys", reflect_own_keys);
    define_method(rt, reflect_obj, "getPrototypeOf", reflect_get_prototype_of);
    define_method(rt, reflect_obj, "setPrototypeOf", reflect_set_prototype_of);
    define_method(rt, reflect_obj, "apply", reflect_apply);
    define_method(rt, reflect_obj, "construct", reflect_construct);
    define_method(rt, reflect_obj, "defineProperty", reflect_define_property);
    define_method(
        rt,
        reflect_obj,
        "getOwnPropertyDescriptor",
        reflect_get_own_property_descriptor,
    );
    define_method(rt, reflect_obj, "isExtensible", reflect_is_extensible);
    define_method(
        rt,
        reflect_obj,
        "preventExtensions",
        reflect_prevent_extensions,
    );
    rt.set_global_str(realm, "Reflect", JsValue::from_object(reflect_obj));
}

pub fn get_proxy(rt: &Runtime, obj_id: ObjectId) -> Option<(JsValue, JsValue, bool)> {
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex == ObjectRecord::NO_EXOTIC {
        return None;
    }
    match *rt.heap.exotics.get(ex) {
        ExoticData::Proxy {
            target,
            handler,
            revoked,
        } => Some((target, handler, revoked)),
        _ => None,
    }
}

pub fn is_proxy_object(rt: &Runtime, val: JsValue) -> bool {
    val.as_object().and_then(|id| get_proxy(rt, id)).is_some()
}

fn require_live_proxy(rt: &Runtime, obj_id: ObjectId) -> Result<(JsValue, JsValue), VmError> {
    let Some((target, handler, revoked)) = get_proxy(rt, obj_id) else {
        return Err(VmError::TypeError("not a Proxy".into()));
    };
    if revoked {
        return Err(VmError::TypeError(
            "Cannot perform operation on a proxy that has been revoked".into(),
        ));
    }
    Ok((target, handler))
}

fn get_trap(
    rt: &mut Runtime,
    realm: RealmId,
    handler: JsValue,
    name: &str,
) -> Result<Option<JsValue>, VmError> {
    let Some(h_id) = handler.as_object() else {
        return Err(VmError::TypeError("Proxy handler is not an object".into()));
    };
    let atom = rt.intern(name);
    let trap = rt.get_object_prop_with_getter(realm, h_id, atom.into())?;
    if trap.is_nullish() {
        Ok(None)
    } else if trap.is_function() {
        Ok(Some(trap))
    } else {
        Err(VmError::TypeError(format!(
            "Proxy trap '{name}' is not a function"
        )))
    }
}

fn prop_key_to_value(rt: &mut Runtime, key: PropKey) -> JsValue {
    match key {
        PropKey::Atom(a) => {
            let s = rt.atoms.get(a).to_string();
            rt.alloc_string_value(&s)
        }
        PropKey::Symbol(sym) => JsValue::from_symbol(sym),
    }
}

pub fn proxy_get(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
    key: PropKey,
    receiver: JsValue,
) -> Result<JsValue, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.push_root(target);
    rt.push_root(handler);
    rt.push_root(receiver);
    let res = if let Some(trap) = get_trap(rt, realm, handler, "get")? {
        let key_val = prop_key_to_value(rt, key);
        rt.call_value(realm, trap, handler, &[target, key_val, receiver])
    } else {
        forward_get(rt, realm, target, key, receiver)
    };
    rt.pop_roots(root);
    res
}

pub fn proxy_set(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
    key: PropKey,
    value: JsValue,
    receiver: JsValue,
) -> Result<bool, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.push_root(target);
    rt.push_root(handler);
    rt.push_root(value);
    rt.push_root(receiver);
    let res = if let Some(trap) = get_trap(rt, realm, handler, "set")? {
        let key_val = prop_key_to_value(rt, key);
        let out = rt.call_value(realm, trap, handler, &[target, key_val, value, receiver])?;
        Ok(rt.is_truthy(out))
    } else {
        forward_set(rt, realm, target, key, value)
    };
    rt.pop_roots(root);
    res
}

pub fn proxy_has(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
    key: PropKey,
) -> Result<bool, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.push_root(target);
    rt.push_root(handler);
    let res = if let Some(trap) = get_trap(rt, realm, handler, "has")? {
        let key_val = prop_key_to_value(rt, key);
        let out = rt.call_value(realm, trap, handler, &[target, key_val])?;
        Ok(rt.is_truthy(out))
    } else {
        Ok(has_target_property(rt, realm, target, key))
    };
    rt.pop_roots(root);
    res
}

pub fn proxy_delete(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
    key: PropKey,
) -> Result<bool, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.push_root(target);
    rt.push_root(handler);
    let res = if let Some(trap) = get_trap(rt, realm, handler, "deleteProperty")? {
        let key_val = prop_key_to_value(rt, key);
        let out = rt.call_value(realm, trap, handler, &[target, key_val])?;
        Ok(rt.is_truthy(out))
    } else if let Some(t_id) = target.as_object() {
        Ok(rt.heap.delete_own_property(t_id, key))
    } else {
        Ok(true)
    };
    rt.pop_roots(root);
    res
}

pub fn proxy_apply(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
    this_arg: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.push_root(target);
    rt.push_root(handler);
    let res = if let Some(trap) = get_trap(rt, realm, handler, "apply")? {
        let args_arr = JsValue::from_array(rt.heap.alloc_array(args.to_vec()));
        rt.call_value(realm, trap, handler, &[target, this_arg, args_arr])
    } else {
        rt.call_value(realm, target, this_arg, args)
    };
    rt.pop_roots(root);
    res
}

pub fn proxy_construct(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.push_root(target);
    rt.push_root(handler);
    let res = if let Some(trap) = get_trap(rt, realm, handler, "construct")? {
        let args_arr = JsValue::from_array(rt.heap.alloc_array(args.to_vec()));
        rt.call_value(
            realm,
            trap,
            handler,
            &[target, args_arr, JsValue::from_object(proxy_id)],
        )
    } else {
        let arr = JsValue::from_array(rt.heap.alloc_array(args.to_vec()));
        reflect_construct(rt, realm, JsValue::UNDEFINED, &[target, arr])
    };
    rt.pop_roots(root);
    res
}

pub fn proxy_own_keys(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
) -> Result<Vec<JsValue>, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.push_root(target);
    rt.push_root(handler);
    let res = if let Some(trap) = get_trap(rt, realm, handler, "ownKeys")? {
        let arr_val = rt.call_value(realm, trap, handler, &[target])?;
        if let Some(arr_id) = arr_val.as_array() {
            Ok(rt.heap.arrays.get(arr_id.0).elements.clone())
        } else {
            Err(VmError::TypeError(
                "ownKeys trap must return an array".into(),
            ))
        }
    } else {
        collect_own_keys(rt, target)
    };
    rt.pop_roots(root);
    res
}

pub fn proxy_get_proto(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
) -> Result<JsValue, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    if let Some(trap) = get_trap(rt, realm, handler, "getPrototypeOf")? {
        let out = rt.call_value(realm, trap, handler, &[target])?;
        if !out.is_null() && !out.is_object() {
            return Err(VmError::TypeError(
                "getPrototypeOf trap must return object or null".into(),
            ));
        }
        return Ok(out);
    }
    if let Some(t_id) = target.as_object() {
        let shape = rt.heap.objects.get(t_id.0).shape;
        return Ok(rt
            .heap
            .shapes
            .get(shape)
            .prototype
            .map(JsValue::from_object)
            .unwrap_or(JsValue::NULL));
    }
    Ok(JsValue::NULL)
}

pub fn proxy_set_proto(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
    proto: JsValue,
) -> Result<bool, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    if let Some(trap) = get_trap(rt, realm, handler, "setPrototypeOf")? {
        let out = rt.call_value(realm, trap, handler, &[target, proto])?;
        return Ok(rt.is_truthy(out));
    }
    if let Some(t_id) = target.as_object() {
        rt.heap.set_object_prototype(t_id, proto.as_object());
        return Ok(true);
    }
    Ok(false)
}

fn has_target_property(rt: &Runtime, realm: RealmId, target: JsValue, key: PropKey) -> bool {
    if let Some(obj_id) = target.as_object() {
        rt.heap.has_property(obj_id, key)
    } else if let Some(arr_id) = target.as_array() {
        let own_prop_hit = if let Some(p) = rt.heap.arrays.get(arr_id.0).props {
            rt.heap.has_property(p, key)
        } else {
            false
        };
        if own_prop_hit {
            true
        } else if let PropKey::Atom(atom) = key {
            if atom == AtomId::LENGTH {
                true
            } else if let Ok(idx) = rt.atoms.get(atom).parse::<usize>() {
                idx < rt.heap.arrays.get(arr_id.0).elements.len()
            } else {
                rt.heap
                    .has_property(rt.realms[realm.0 as usize].array_proto, key)
            }
        } else {
            rt.heap
                .has_property(rt.realms[realm.0 as usize].array_proto, key)
        }
    } else {
        false
    }
}

fn forward_get(
    rt: &mut Runtime,
    realm: RealmId,
    target: JsValue,
    key: PropKey,
    receiver: JsValue,
) -> Result<JsValue, VmError> {
    if let Some(obj_id) = target.as_object() {
        rt.get_object_prop_with_receiver(realm, obj_id, receiver, key)
    } else if let Some(arr_id) = target.as_array() {
        if key == PropKey::Atom(AtomId::LENGTH) {
            return Ok(JsValue::from_int32(
                rt.heap.arrays.get(arr_id.0).elements.len() as i32,
            ));
        }
        if let PropKey::Atom(atom) = key {
            if let Ok(idx) = rt.atoms.get(atom).parse::<usize>() {
                return Ok(rt
                    .heap
                    .arrays
                    .get(arr_id.0)
                    .elements
                    .get(idx)
                    .copied()
                    .unwrap_or(JsValue::UNDEFINED));
            }
        }
        if let Some(props) = rt.heap.arrays.get(arr_id.0).props {
            if rt.heap.has_property(props, key) {
                return rt.get_object_prop_with_receiver(realm, props, receiver, key);
            }
        }
        let ap = rt.realms[realm.0 as usize].array_proto;
        rt.get_object_prop_with_receiver(realm, ap, receiver, key)
    } else {
        Ok(JsValue::UNDEFINED)
    }
}

fn forward_set(
    rt: &mut Runtime,
    realm: RealmId,
    target: JsValue,
    key: PropKey,
    val: JsValue,
) -> Result<bool, VmError> {
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            return proxy_set(rt, realm, obj_id, key, val, target);
        }
        if let Some((existing, flags)) = rt.heap.lookup_property_entry(obj_id, key) {
            if flags.is_accessor() {
                let setter = existing
                    .as_accessor()
                    .map(|id| rt.heap.accessors.get(id.0).setter)
                    .unwrap_or(JsValue::UNDEFINED);
                if setter.is_function() {
                    rt.call_value(realm, setter, target, &[val])?;
                    return Ok(true);
                }
                return Ok(false);
            }
        }
        Ok(rt.heap.set_own_property_key(obj_id, key, val))
    } else {
        Ok(false)
    }
}

fn collect_own_keys(rt: &mut Runtime, target: JsValue) -> Result<Vec<JsValue>, VmError> {
    let mut keys = Vec::new();
    let root_mark = rt.push_root(target);
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            let res = proxy_own_keys(rt, rt.default_realm(), obj_id);
            rt.pop_roots(root_mark);
            return res;
        }
        let atoms = rt.heap.own_all_atoms(obj_id);
        for a in atoms {
            if rt.atoms.get(a).starts_with('\0') {
                continue;
            }
            let s = rt.atoms.get(a).to_string();
            let k = rt.alloc_string_value(&s);
            rt.push_root(k);
            keys.push(k);
        }
        let syms = rt.heap.own_symbol_keys(obj_id);
        for s in syms {
            keys.push(JsValue::from_symbol(s));
        }
    } else if let Some(arr_id) = target.as_array() {
        let len = rt.heap.arrays.get(arr_id.0).elements.len();
        for i in 0..len {
            let s = i.to_string();
            let k = rt.alloc_string_value(&s);
            rt.push_root(k);
            keys.push(k);
        }
        keys.push(JsValue::try_from_inline_ascii("length").unwrap());
        if let Some(p) = rt.heap.arrays.get(arr_id.0).props {
            let atoms = rt.heap.own_all_atoms(p);
            for a in atoms {
                if rt.atoms.get(a).starts_with('\0') {
                    continue;
                }
                let s = rt.atoms.get(a).to_string();
                let k = rt.alloc_string_value(&s);
                rt.push_root(k);
                keys.push(k);
            }
        }
    }
    rt.pop_roots(root_mark);
    Ok(keys)
}

fn alloc_proxy(rt: &mut Runtime, target: JsValue, handler: JsValue) -> Result<ObjectId, VmError> {
    if (!target.is_object() && !target.is_array() && !target.is_function()) || !handler.is_object()
    {
        return Err(VmError::TypeError(
            "Cannot create proxy with a non-object as target or handler".into(),
        ));
    }
    let obj = rt.heap.alloc_object_with_exotic(
        None,
        ExoticData::Proxy {
            target,
            handler,
            revoked: false,
        },
    );
    Ok(obj)
}

fn ctor_proxy(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let handler = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    Ok(JsValue::from_object(alloc_proxy(rt, target, handler)?))
}

fn proxy_revocable(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let handler = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let proxy_obj = alloc_proxy(rt, target, handler)?;
    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    let res = rt.heap.alloc_object(Some(obj_proto));
    let p_atom = rt.intern("proxy");
    let r_atom = rt.intern("revoke");
    rt.heap
        .set_own_property(res, p_atom, JsValue::from_object(proxy_obj));
    let revoke_fn = rt.heap.register_native_fn(r_atom, revoke_proxy_fn);
    let backing = rt.heap.ensure_native_backing_object(revoke_fn, obj_proto);
    let target_slot = rt.intern("__proxy");
    rt.heap
        .set_own_property(backing, target_slot, JsValue::from_object(proxy_obj));
    // Capture via a tiny JS closure so revoke() holds a reference to `proxy_obj` cleanly.
    let helper_atom = rt.intern("__revoke_proxy_obj");
    let rv_val = JsValue::from_native_fn(revoke_fn);
    rt.set_global(realm, helper_atom, rv_val);
    let proxy_val = JsValue::from_object(proxy_obj);
    let p_tmp = rt.intern("__tmp_proxy");
    rt.set_global(realm, p_tmp, proxy_val);
    let closure = rt.eval_script(
        realm,
        "(function(fn, p){ return function(){ fn(p); }; })(__revoke_proxy_obj, __tmp_proxy)",
        false,
    )?;
    rt.set_global(realm, helper_atom, JsValue::UNDEFINED);
    rt.set_global(realm, p_tmp, JsValue::UNDEFINED);
    rt.heap.set_own_property(res, r_atom, closure);
    Ok(JsValue::from_object(res))
}

fn revoke_proxy_fn(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if let Some(obj_id) = args.first().copied().and_then(|v| v.as_object()) {
        let ex = rt.heap.objects.get(obj_id.0).exotic;
        if ex != ObjectRecord::NO_EXOTIC {
            if let ExoticData::Proxy {
                target,
                handler,
                revoked,
            } = rt.heap.exotics.get_mut(ex)
            {
                *target = JsValue::NULL;
                *handler = JsValue::NULL;
                *revoked = true;
            }
        }
    }
    Ok(JsValue::UNDEFINED)
}

fn require_obj_arg(args: &[JsValue], op: &str) -> Result<JsValue, VmError> {
    let v = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if v.is_object() || v.is_array() || v.is_function() {
        Ok(v)
    } else {
        Err(VmError::TypeError(format!(
            "Reflect.{op} called on non-object"
        )))
    }
}

fn reflect_get(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "get")?;
    let key = rt.value_to_prop_key(args.get(1).copied().unwrap_or(JsValue::UNDEFINED));
    let receiver = args.get(2).copied().unwrap_or(target);
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            return proxy_get(rt, realm, obj_id, key, receiver);
        }
    }
    forward_get(rt, realm, target, key, receiver)
}

fn reflect_set(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "set")?;
    let key = rt.value_to_prop_key(args.get(1).copied().unwrap_or(JsValue::UNDEFINED));
    let val = args.get(2).copied().unwrap_or(JsValue::UNDEFINED);
    let receiver = args.get(3).copied().unwrap_or(target);
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            return Ok(JsValue::from_bool(proxy_set(
                rt, realm, obj_id, key, val, receiver,
            )?));
        }
    }
    Ok(JsValue::from_bool(forward_set(
        rt, realm, target, key, val,
    )?))
}

fn reflect_has(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "has")?;
    let key = rt.value_to_prop_key(args.get(1).copied().unwrap_or(JsValue::UNDEFINED));
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            return Ok(JsValue::from_bool(proxy_has(rt, realm, obj_id, key)?));
        }
    }
    Ok(JsValue::from_bool(has_target_property(
        rt, realm, target, key,
    )))
}

fn reflect_delete_property(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "deleteProperty")?;
    let key = rt.value_to_prop_key(args.get(1).copied().unwrap_or(JsValue::UNDEFINED));
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            return Ok(JsValue::from_bool(proxy_delete(rt, realm, obj_id, key)?));
        }
        return Ok(JsValue::from_bool(rt.heap.delete_own_property(obj_id, key)));
    }
    Ok(JsValue::TRUE)
}

fn reflect_own_keys(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "ownKeys")?;
    let keys = if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            proxy_own_keys(rt, realm, obj_id)?
        } else {
            collect_own_keys(rt, target)?
        }
    } else {
        collect_own_keys(rt, target)?
    };
    Ok(JsValue::from_array(rt.heap.alloc_array(keys)))
}

fn reflect_get_prototype_of(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "getPrototypeOf")?;
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            return proxy_get_proto(rt, realm, obj_id);
        }
        let shape = rt.heap.objects.get(obj_id.0).shape;
        return Ok(rt
            .heap
            .shapes
            .get(shape)
            .prototype
            .map(JsValue::from_object)
            .unwrap_or(JsValue::NULL));
    }
    if target.is_array() {
        return Ok(JsValue::from_object(
            rt.realms[realm.0 as usize].array_proto,
        ));
    }
    if target.is_function() {
        return Ok(JsValue::from_object(
            rt.realms[realm.0 as usize].function_proto,
        ));
    }
    Ok(JsValue::NULL)
}

fn reflect_set_prototype_of(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "setPrototypeOf")?;
    let proto = args.get(1).copied().unwrap_or(JsValue::NULL);
    if !proto.is_null() && !proto.is_object() {
        return Err(VmError::TypeError(
            "prototype must be an object or null".into(),
        ));
    }
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            return Ok(JsValue::from_bool(proxy_set_proto(
                rt, realm, obj_id, proto,
            )?));
        }
        rt.heap.set_object_prototype(obj_id, proto.as_object());
        return Ok(JsValue::TRUE);
    }
    Ok(JsValue::FALSE)
}

fn reflect_apply(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let this_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let arg_list = args
        .get(2)
        .copied()
        .and_then(|v| v.as_array())
        .map(|aid| rt.heap.arrays.get(aid.0).elements.clone())
        .unwrap_or_default();
    rt.call_value(realm, target, this_arg, &arg_list)
}

fn reflect_construct(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let arg_list = args
        .get(1)
        .copied()
        .and_then(|v| v.as_array())
        .map(|aid| rt.heap.arrays.get(aid.0).elements.clone())
        .unwrap_or_default();
    let helper = rt.intern("__reflect_ctor");
    let helper_args = rt.intern("__reflect_args");
    rt.set_global(realm, helper, target);
    let arr_val = JsValue::from_array(rt.heap.alloc_array(arg_list));
    rt.set_global(realm, helper_args, arr_val);
    let res = rt.eval_script(realm, "new __reflect_ctor(...__reflect_args)", false);
    rt.set_global(realm, helper, JsValue::UNDEFINED);
    rt.set_global(realm, helper_args, JsValue::UNDEFINED);
    res
}

fn reflect_define_property(
    rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target_val = require_obj_arg(args, "defineProperty")?;
    let Some(target) = target_val.as_object() else {
        return Ok(JsValue::FALSE);
    };
    let key = rt.value_to_prop_key(args.get(1).copied().unwrap_or(JsValue::UNDEFINED));
    let Some(desc) = args.get(2).copied().and_then(|v| v.as_object()) else {
        return Err(VmError::TypeError(
            "property description must be an object".into(),
        ));
    };
    if !rt.heap.is_extensible(target)
        && rt
            .heap
            .shapes
            .lookup_entry(rt.heap.objects.get(target.0).shape, key)
            .is_none()
    {
        return Ok(JsValue::FALSE);
    }
    let val = rt.heap.get_property(desc, AtomId::VALUE);
    let mut flags = 0u8;
    if rt.is_truthy(rt.heap.get_property(desc, AtomId::WRITABLE)) {
        flags |= PropertyFlags::WRITABLE;
    }
    if rt.is_truthy(rt.heap.get_property(desc, AtomId::ENUMERABLE)) {
        flags |= PropertyFlags::ENUMERABLE;
    }
    if rt.is_truthy(rt.heap.get_property(desc, AtomId::CONFIGURABLE)) {
        flags |= PropertyFlags::CONFIGURABLE;
    }
    rt.heap
        .set_own_property_with_flags(target, key, val, PropertyFlags(flags));
    Ok(JsValue::TRUE)
}

fn reflect_get_own_property_descriptor(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target_val = require_obj_arg(args, "getOwnPropertyDescriptor")?;
    let Some(target) = target_val.as_object() else {
        return Ok(JsValue::UNDEFINED);
    };
    let key = rt.value_to_prop_key(args.get(1).copied().unwrap_or(JsValue::UNDEFINED));
    let shape = rt.heap.objects.get(target.0).shape;
    let Some(entry) = rt.heap.shapes.lookup_entry(shape, key) else {
        return Ok(JsValue::UNDEFINED);
    };
    let slots_id = rt.heap.objects.get(target.0).slots;
    let stored = rt.heap.prop_slots.get(slots_id.0).values[entry.offset as usize];
    let proto = rt.realms[realm.0 as usize].object_proto;
    let desc = rt.heap.alloc_object(Some(proto));
    rt.heap.set_own_property(desc, AtomId::VALUE, stored);
    rt.heap.set_own_property(
        desc,
        AtomId::WRITABLE,
        JsValue::from_bool(entry.flags.is_writable()),
    );
    rt.heap.set_own_property(
        desc,
        AtomId::ENUMERABLE,
        JsValue::from_bool(entry.flags.is_enumerable()),
    );
    rt.heap.set_own_property(
        desc,
        AtomId::CONFIGURABLE,
        JsValue::from_bool(entry.flags.is_configurable()),
    );
    Ok(JsValue::from_object(desc))
}

fn reflect_is_extensible(
    rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "isExtensible")?;
    if let Some(obj) = target.as_object() {
        return Ok(JsValue::from_bool(rt.heap.is_extensible(obj)));
    }
    Ok(JsValue::TRUE)
}

fn reflect_prevent_extensions(
    rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "preventExtensions")?;
    if let Some(obj) = target.as_object() {
        rt.heap.prevent_extensions(obj);
    }
    Ok(JsValue::TRUE)
}
