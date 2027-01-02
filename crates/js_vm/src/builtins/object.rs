use js_common::AtomId;

use crate::arena::RealmId;
use crate::builtins::define_method;
use crate::embedder::VmError;
use crate::shape::{PropKey, PropertyFlags};
use crate::value::JsValue;
use crate::vm::Runtime;

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    define_method(rt, obj_proto, "hasOwnProperty", proto_has_own_property);
    define_method(
        rt,
        obj_proto,
        "propertyIsEnumerable",
        proto_property_is_enumerable,
    );
    define_method(rt, obj_proto, "isPrototypeOf", proto_is_prototype_of);
    define_method(rt, obj_proto, "toString", proto_to_string);
    define_method(rt, obj_proto, "toLocaleString", proto_to_locale_string);
    define_method(rt, obj_proto, "valueOf", proto_value_of);

    let ctor_id = rt.heap.register_native_ctor(AtomId::OBJECT, ctor_object);
    let ctor_val = JsValue::from_native_fn(ctor_id);
    let backing = rt.heap.ensure_native_backing_object(ctor_id, obj_proto);
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(obj_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        obj_proto,
        AtomId::CONSTRUCTOR.into(),
        ctor_val,
        PropertyFlags::BUILTIN_METHOD,
    );

    define_method(rt, backing, "create", object_create);
    define_method(rt, backing, "keys", object_keys);
    define_method(rt, backing, "values", object_values);
    define_method(rt, backing, "entries", object_entries);
    define_method(rt, backing, "fromEntries", object_from_entries);
    define_method(rt, backing, "groupBy", object_group_by);
    define_method(rt, backing, "assign", object_assign);
    define_method(rt, backing, "defineProperty", object_define_property);
    define_method(rt, backing, "defineProperties", object_define_properties);
    define_method(
        rt,
        backing,
        "getOwnPropertyNames",
        object_get_own_property_names,
    );
    define_method(
        rt,
        backing,
        "getOwnPropertySymbols",
        object_get_own_property_symbols,
    );
    define_method(
        rt,
        backing,
        "getOwnPropertyDescriptor",
        object_get_own_property_descriptor,
    );
    define_method(
        rt,
        backing,
        "getOwnPropertyDescriptors",
        object_get_own_property_descriptors,
    );
    define_method(rt, backing, "getPrototypeOf", object_get_prototype_of);
    define_method(rt, backing, "setPrototypeOf", object_set_prototype_of);
    define_method(rt, backing, "freeze", object_freeze);
    define_method(rt, backing, "isFrozen", object_is_frozen);
    define_method(rt, backing, "seal", object_seal);
    define_method(rt, backing, "isSealed", object_is_sealed);
    define_method(rt, backing, "preventExtensions", object_prevent_extensions);
    define_method(rt, backing, "isExtensible", object_is_extensible);
    define_method(rt, backing, "is", object_is);
    define_method(rt, backing, "hasOwn", object_has_own);

    let name = rt.atoms.intern("Object");
    rt.set_global(realm, name, ctor_val);
}

fn ctor_object(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if let Some(&v) = args.first() {
        if !v.is_nullish() {
            return Ok(v);
        }
    }
    rt.gc_safepoint()?;
    let proto = rt.realms[realm.0 as usize].object_proto;
    Ok(JsValue::from_object(rt.heap.alloc_object(Some(proto))))
}

fn proto_has_own_property(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let key_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let key = rt.value_to_prop_key(key_val);
    if let Some(obj_id) = this.as_object() {
        let shape = rt.heap.objects.get(obj_id.0).shape;
        return Ok(JsValue::from_bool(
            rt.heap.shapes.lookup_entry(shape, key).is_some(),
        ));
    }
    if let Some(fn_id) = this.as_function() {
        if let Some(backing) = rt.heap.functions.get(fn_id.0).backing_object {
            if rt.heap.lookup_own_property_entry(backing, key).is_some() {
                return Ok(JsValue::TRUE);
            }
        }
        let func = rt.heap.functions.get(fn_id.0);
        let present = match key {
            PropKey::Atom(AtomId::PROTOTYPE) => rt.function_has_own_prototype(fn_id),
            PropKey::Atom(AtomId::NAME) => !func.name_deleted,
            PropKey::Atom(AtomId::LENGTH) => !func.length_deleted,
            _ => false,
        };
        return Ok(JsValue::from_bool(present));
    }
    if let Some(nf_id) = this.as_native_fn() {
        if matches!(key, PropKey::Atom(AtomId::NAME | AtomId::LENGTH)) {
            return Ok(JsValue::TRUE);
        }
        if let Some(backing) = rt
            .heap
            .native_fn(nf_id)
            .and_then(|entry| entry.backing_object)
        {
            return Ok(JsValue::from_bool(
                rt.heap.lookup_own_property_entry(backing, key).is_some(),
            ));
        }
        return Ok(JsValue::FALSE);
    }
    if let Some(host_id) = this.as_host_object() {
        return Ok(JsValue::from_bool(
            rt.host_has_own_property(realm, host_id, key)?,
        ));
    }
    Ok(JsValue::FALSE)
}

fn proto_to_string(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    if this.is_undefined() {
        return Ok(rt.alloc_string_value("[object Undefined]"));
    }
    if this.is_null() {
        return Ok(rt.alloc_string_value("[object Null]"));
    }
    if let Some(obj_id) = this.as_object() {
        let tag_key = PropKey::Symbol(crate::arena::SymbolId::TO_STRING_TAG);
        let tag_val = rt.get_object_prop_with_getter(realm, obj_id, tag_key)?;
        if tag_val.is_string() {
            let s = rt.format_value(tag_val);
            return Ok(rt.alloc_string_value(&format!("[object {s}]")));
        }
        let ex = rt.heap.objects.get(obj_id.0).exotic;
        if ex != crate::heap::ObjectRecord::NO_EXOTIC {
            let label = match rt.heap.exotics.get(ex) {
                crate::heap::ExoticData::Error { .. } => "[object Error]",
                crate::heap::ExoticData::Date(_) => "[object Date]",
                crate::heap::ExoticData::Promise(_) => "[object Promise]",
                crate::heap::ExoticData::AsyncFromSyncIterator { .. } => "[object Object]",
                crate::heap::ExoticData::Generator(gen) => {
                    if gen.is_async {
                        "[object AsyncGenerator]"
                    } else {
                        "[object Generator]"
                    }
                }
                crate::heap::ExoticData::RegExp(_) => "[object RegExp]",
                crate::heap::ExoticData::Map(_) => "[object Map]",
                crate::heap::ExoticData::Set(_) => "[object Set]",
                crate::heap::ExoticData::WeakMap(_) => "[object WeakMap]",
                crate::heap::ExoticData::WeakSet(_) => "[object WeakSet]",
                crate::heap::ExoticData::WeakRef(_) => "[object WeakRef]",
                crate::heap::ExoticData::ArrayBuffer(_) => "[object ArrayBuffer]",
                crate::heap::ExoticData::TypedArray(_) => "[object TypedArray]",
                crate::heap::ExoticData::DataView { .. } => "[object DataView]",
                crate::heap::ExoticData::Proxy { .. } => "[object Object]",
                crate::heap::ExoticData::HtmlDda => "[object Object]",
            };
            return Ok(rt.alloc_string_value(label));
        }
        return Ok(rt.alloc_string_value("[object Object]"));
    }
    if let Some(host_id) = this.as_host_object() {
        if rt.host_is_callable(host_id) {
            return Ok(rt.alloc_string_value("[object Function]"));
        }
        let name = {
            let host = rt.heap.host_objects.get(host_id.0).borrow();
            host.type_name().to_string()
        };
        return Ok(rt.alloc_string_value(&format!("[object {name}]")));
    }
    let label = if this.is_array() {
        "[object Array]"
    } else if this.is_function() {
        "[object Function]"
    } else if this.is_string() {
        "[object String]"
    } else if this.is_number() {
        "[object Number]"
    } else if this.is_bool() {
        "[object Boolean]"
    } else if this.is_symbol() {
        "[object Symbol]"
    } else {
        "[object Object]"
    };
    Ok(rt.alloc_string_value(label))
}

fn proto_property_is_enumerable(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let key = rt.value_to_prop_key(args.first().copied().unwrap_or(JsValue::UNDEFINED));
    if let Some(obj_id) = this.as_object() {
        let shape = rt.heap.objects.get(obj_id.0).shape;
        if let Some(entry) = rt.heap.shapes.lookup_entry(shape, key) {
            return Ok(JsValue::from_bool(entry.flags.is_enumerable()));
        }
    }
    if let Some(host_id) = this.as_host_object() {
        if let Some(desc) = rt.host_own_property_descriptor(realm, host_id, key)? {
            return Ok(JsValue::from_bool(desc.enumerable.unwrap_or(false)));
        }
    }
    Ok(JsValue::FALSE)
}

fn proto_is_prototype_of(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(proto_id) = this.as_object() else {
        return Ok(JsValue::FALSE);
    };
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let mut cur = if let Some(target_id) = target.as_object() {
        rt.heap
            .shapes
            .get(rt.heap.objects.get(target_id.0).shape)
            .prototype
    } else if let Some(host_id) = target.as_host_object() {
        rt.host_prototype(realm, host_id)
    } else {
        return Ok(JsValue::FALSE);
    };
    let mut hops = 0usize;
    while let Some(id) = cur {
        if id == proto_id {
            return Ok(JsValue::TRUE);
        }
        if hops > 1024 {
            break;
        }
        cur = rt
            .heap
            .shapes
            .get(rt.heap.objects.get(id.0).shape)
            .prototype;
        hops += 1;
    }
    Ok(JsValue::FALSE)
}

fn proto_value_of(
    _rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(this)
}

fn proto_to_locale_string(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    if this.is_undefined() || this.is_null() {
        return Err(VmError::TypeError(
            "Object.prototype.toLocaleString called on null or undefined".into(),
        ));
    }
    let target = if let Some(obj_id) = this.as_object() {
        Some(obj_id)
    } else if let Some(arr_id) = this.as_array() {
        Some(rt.heap.ensure_array_backing_object(arr_id))
    } else {
        None
    };
    let Some(obj_id) = target else {
        return Ok(rt.alloc_string_value(&rt.format_value(this)));
    };
    let root = rt.push_root(this);
    let to_string = match rt.get_object_prop_with_getter(realm, obj_id, AtomId::TO_STRING.into()) {
        Ok(v) => v,
        Err(e) => {
            rt.pop_roots(root);
            return Err(e);
        }
    };
    let result = if to_string.is_function() {
        rt.call_value(realm, to_string, this, &[])
    } else {
        proto_to_string(rt, realm, this, &[])
    };
    rt.pop_roots(root);
    result
}

fn object_create(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let proto = match args.first().copied().unwrap_or(JsValue::NULL) {
        v if v.is_null() => None,
        v if v.is_object() => v.as_object(),
        _ => {
            return Err(VmError::TypeError(
                "Object.create prototype must be an object or null".into(),
            ));
        }
    };
    rt.gc_safepoint()?;
    let obj = rt.heap.alloc_object(proto);
    let obj_val = JsValue::from_object(obj);
    if let Some(&props) = args.get(1) {
        if !props.is_undefined() {
            let root = rt.push_root(obj_val);
            let res = object_define_properties(rt, realm, JsValue::UNDEFINED, &[obj_val, props]);
            rt.pop_roots(root);
            res?;
        }
    }
    Ok(obj_val)
}

fn object_keys(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let mut keys = Vec::new();
    let root_mark = rt.push_root(target);
    if let Some(host_id) = target.as_host_object() {
        let res = (|| -> Result<JsValue, VmError> {
            let pks = rt.host_enumerable_own_keys(realm, host_id, false)?;
            for pk in pks {
                let k = rt.prop_key_to_value(pk);
                rt.push_root(k);
                keys.push(k);
            }
            let _ = rt.gc_safepoint();
            Ok(JsValue::from_array(rt.heap.alloc_array(keys)))
        })();
        rt.pop_roots(root_mark);
        return res;
    }
    if let Some(obj) = target.as_object() {
        if crate::builtins::proxy_reflect::get_proxy(rt, obj).is_some() {
            let all = proxy_enumerable_string_keys(rt, realm, obj)?;
            for k in all {
                rt.push_root(k);
                keys.push(k);
            }
            let arr = JsValue::from_array(rt.heap.alloc_array(keys));
            rt.pop_roots(root_mark);
            return Ok(arr);
        }
        let atoms = rt.heap.own_enumerable_atoms(obj);
        for a in atoms {
            let s = rt.atoms.get(a);
            if s.starts_with('\0') {
                continue;
            }
            let s = s.to_string();
            let k = rt.alloc_string_value(&s);
            rt.push_root(k);
            keys.push(k);
        }
    } else if let Some(arr) = target.as_array() {
        let len = rt.heap.arrays.get(arr.0).elements.len();
        for i in 0..len {
            let s = i.to_string();
            let k = rt.alloc_string_value(&s);
            rt.push_root(k);
            keys.push(k);
        }
        if let Some(p) = rt.heap.arrays.get(arr.0).props {
            let atoms = rt.heap.own_enumerable_atoms(p);
            for a in atoms {
                let s = rt.atoms.get(a);
                if s.starts_with('\0') {
                    continue;
                }
                let s = s.to_string();
                let k = rt.alloc_string_value(&s);
                rt.push_root(k);
                keys.push(k);
            }
        }
    }
    let _ = rt.gc_safepoint();
    let arr = JsValue::from_array(rt.heap.alloc_array(keys));
    rt.pop_roots(root_mark);
    Ok(arr)
}

fn object_values(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let mut values = Vec::new();
    if let Some(host_id) = target.as_host_object() {
        let root_mark = rt.push_root(target);
        let res = (|| -> Result<JsValue, VmError> {
            let pks = rt.host_enumerable_own_keys(realm, host_id, false)?;
            for pk in pks {
                let v = rt.host_get_prop(realm, host_id, pk)?;
                rt.push_root(v);
                values.push(v);
            }
            let _ = rt.gc_safepoint();
            Ok(JsValue::from_array(rt.heap.alloc_array(values)))
        })();
        rt.pop_roots(root_mark);
        return res;
    }
    if let Some(obj) = target.as_object() {
        if crate::builtins::proxy_reflect::get_proxy(rt, obj).is_some() {
            let all = proxy_enumerable_string_keys(rt, realm, obj)?;
            let proxy_root = rt.push_root(target);
            for k in all {
                rt.push_root(k);
                let key = rt.value_to_prop_key(k);
                let v = rt.get_object_prop_with_getter(realm, obj, key)?;
                rt.push_root(v);
                values.push(v);
            }
            let _ = rt.gc_safepoint();
            let arr = JsValue::from_array(rt.heap.alloc_array(values));
            rt.pop_roots(proxy_root);
            return Ok(arr);
        }
        let atoms = rt.heap.own_enumerable_atoms(obj);
        let root_mark = rt.push_root(target);
        for a in atoms {
            if rt.atoms.get(a).starts_with('\0') {
                continue;
            }
            let v = rt.get_object_prop_with_getter(realm, obj, a.into())?;
            values.push(v);
        }
        rt.pop_roots(root_mark);
    } else if let Some(arr) = target.as_array() {
        values = rt.heap.arrays.get(arr.0).elements.clone();
    }
    rt.gc_safepoint()?;
    Ok(JsValue::from_array(rt.heap.alloc_array(values)))
}

fn object_entries(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let mut entries = Vec::new();
    let root_mark = rt.push_root(target);
    if let Some(host_id) = target.as_host_object() {
        let res = (|| -> Result<JsValue, VmError> {
            let pks = rt.host_enumerable_own_keys(realm, host_id, false)?;
            for pk in pks {
                let k = rt.prop_key_to_value(pk);
                rt.push_root(k);
                let v = rt.host_get_prop(realm, host_id, pk)?;
                rt.push_root(v);
                let pair = JsValue::from_array(rt.heap.alloc_array(vec![k, v]));
                rt.push_root(pair);
                entries.push(pair);
            }
            let _ = rt.gc_safepoint();
            Ok(JsValue::from_array(rt.heap.alloc_array(entries)))
        })();
        rt.pop_roots(root_mark);
        return res;
    }
    if let Some(obj) = target.as_object() {
        if crate::builtins::proxy_reflect::get_proxy(rt, obj).is_some() {
            let all = proxy_enumerable_string_keys(rt, realm, obj)?;
            for k in all {
                rt.push_root(k);
                let key = rt.value_to_prop_key(k);
                let v = rt.get_object_prop_with_getter(realm, obj, key)?;
                rt.push_root(v);
                let pair = JsValue::from_array(rt.heap.alloc_array(vec![k, v]));
                rt.push_root(pair);
                entries.push(pair);
            }
            let arr = JsValue::from_array(rt.heap.alloc_array(entries));
            rt.pop_roots(root_mark);
            return Ok(arr);
        }
        let atoms = rt.heap.own_enumerable_atoms(obj);
        for a in atoms {
            if rt.atoms.get(a).starts_with('\0') {
                continue;
            }
            let ks = rt.atoms.get(a).to_string();
            let k = rt.alloc_string_value(&ks);
            let v = rt.get_object_prop_with_getter(realm, obj, a.into())?;
            let pair = rt.heap.alloc_array(vec![k, v]);
            let pair_val = JsValue::from_array(pair);
            rt.push_root(pair_val);
            entries.push(pair_val);
        }
    }
    rt.pop_roots(root_mark);
    rt.gc_safepoint()?;
    Ok(JsValue::from_array(rt.heap.alloc_array(entries)))
}

fn resolve_backing_object(rt: &Runtime, val: JsValue) -> Option<crate::arena::ObjectId> {
    if let Some(obj) = val.as_object() {
        Some(obj)
    } else if let Some(fn_id) = val.as_function() {
        rt.heap.functions.get(fn_id.0).backing_object
    } else if let Some(nf_id) = val.as_native_fn() {
        rt.heap.native_fns[nf_id.0 as usize].backing_object
    } else if let Some(arr_id) = val.as_array() {
        rt.heap.arrays.get(arr_id.0).props
    } else {
        None
    }
}

fn ensure_backing_object(
    rt: &mut Runtime,
    realm: RealmId,
    val: JsValue,
) -> Option<crate::arena::ObjectId> {
    if let Some(obj) = rt.ensure_define_target(realm, val) {
        Some(obj)
    } else if let Some(arr_id) = val.as_array() {
        Some(rt.heap.ensure_array_backing_object(arr_id))
    } else {
        None
    }
}

fn descriptor_is_enumerable(rt: &Runtime, desc: JsValue) -> bool {
    let Some(desc_obj) = desc.as_object() else {
        return false;
    };
    if !rt.heap.has_property(desc_obj, AtomId::ENUMERABLE.into()) {
        return false;
    }
    rt.is_truthy(rt.heap.get_property(desc_obj, AtomId::ENUMERABLE))
}

fn proxy_enumerable_keys(
    rt: &mut Runtime,
    realm: RealmId,
    obj: crate::arena::ObjectId,
    strings_only: bool,
) -> Result<Vec<JsValue>, VmError> {
    let all = crate::builtins::proxy_reflect::proxy_own_keys(rt, realm, obj)?;
    let root_mark = rt.roots.len();
    let mut out = Vec::new();
    for k in all {
        if strings_only && k.is_symbol() {
            continue;
        }
        rt.push_root(k);
        let key = rt.value_to_prop_key(k);
        let desc =
            crate::builtins::proxy_reflect::proxy_get_own_property_descriptor(rt, realm, obj, key)?;
        rt.push_root(desc);
        if descriptor_is_enumerable(rt, desc) {
            out.push(k);
        }
    }
    rt.pop_roots(root_mark);
    Ok(out)
}

fn proxy_enumerable_string_keys(
    rt: &mut Runtime,
    realm: RealmId,
    obj: crate::arena::ObjectId,
) -> Result<Vec<JsValue>, VmError> {
    proxy_enumerable_keys(rt, realm, obj, true)
}

fn proxy_filtered_own_keys(
    rt: &mut Runtime,
    realm: RealmId,
    obj: crate::arena::ObjectId,
    want_symbols: bool,
) -> Result<Vec<JsValue>, VmError> {
    let all = crate::builtins::proxy_reflect::proxy_own_keys(rt, realm, obj)?;
    let root_mark = rt.roots.len();
    let mut out = Vec::new();
    for k in all {
        if k.is_symbol() == want_symbols {
            rt.push_root(k);
            out.push(k);
        }
    }
    rt.pop_roots(root_mark);
    Ok(out)
}

fn object_assign(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(&target_val) = args.first() else {
        return Err(VmError::TypeError(
            "cannot convert undefined to object".into(),
        ));
    };
    let target_val_is_proxy = target_val
        .as_object()
        .is_some_and(|obj| crate::builtins::proxy_reflect::get_proxy(rt, obj).is_some());
    let target_host = if target_val_is_proxy {
        None
    } else {
        target_val.as_host_object()
    };
    let target = if target_val_is_proxy {
        target_val.as_object()
    } else if target_host.is_some() {
        None
    } else {
        ensure_backing_object(rt, realm, target_val)
    };
    if target.is_none() && target_host.is_none() {
        return Err(VmError::TypeError(
            "Object.assign target must be an object".into(),
        ));
    }
    let root_mark = rt.push_root(target_val);
    let assign_prop = |rt: &mut Runtime, key: PropKey, v: JsValue| -> Result<(), VmError> {
        if target_val_is_proxy {
            let target = target.unwrap();
            let ok =
                crate::builtins::proxy_reflect::proxy_set(rt, realm, target, key, v, target_val)?;
            if !ok {
                return Err(VmError::TypeError(
                    "Cannot assign property on Proxy target".into(),
                ));
            }
        } else if let Some(host_id) = target_host {
            rt.host_set_prop(realm, host_id, key, v, true)?;
        } else {
            rt.heap.set_own_property_key(target.unwrap(), key, v);
        }
        Ok(())
    };
    for &src_val in &args[1..] {
        if src_val.is_nullish() {
            continue;
        }
        let src_proxy = src_val
            .as_object()
            .filter(|&obj| crate::builtins::proxy_reflect::get_proxy(rt, obj).is_some());
        if let Some(src_obj) = src_proxy {
            let keys = proxy_enumerable_keys(rt, realm, src_obj, false)?;
            for k in keys {
                rt.push_root(k);
                let key = rt.value_to_prop_key(k);
                let v = rt.get_object_prop_with_getter(realm, src_obj, key)?;
                rt.push_root(v);
                assign_prop(rt, key, v)?;
            }
        } else if let Some(host_id) = src_val.as_host_object() {
            let keys = rt.host_enumerable_own_keys(realm, host_id, true)?;
            for key in keys {
                let item_mark = rt.roots.len();
                if let PropKey::Symbol(sym) = key {
                    rt.push_root(JsValue::from_symbol(sym));
                }
                let v = match rt.host_get_prop(realm, host_id, key) {
                    Ok(v) => v,
                    Err(err) => {
                        rt.pop_roots(item_mark);
                        rt.pop_roots(root_mark);
                        return Err(err);
                    }
                };
                rt.push_root(v);
                let assigned = assign_prop(rt, key, v);
                rt.pop_roots(item_mark);
                if let Err(err) = assigned {
                    rt.pop_roots(root_mark);
                    return Err(err);
                }
            }
        } else if let Some(src) = resolve_backing_object(rt, src_val) {
            let atoms = rt.heap.own_enumerable_atoms(src);
            for a in atoms {
                if rt.atoms.get(a).starts_with('\0') {
                    continue;
                }
                let v = rt.get_object_prop_with_getter(realm, src, a.into())?;
                rt.push_root(v);
                assign_prop(rt, a.into(), v)?;
            }
        }
    }
    rt.pop_roots(root_mark);
    Ok(target_val)
}

fn object_define_property(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let key_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let desc_val = args.get(2).copied().unwrap_or(JsValue::UNDEFINED);
    if let Some(proxy_obj) = target_val.as_object() {
        if crate::builtins::proxy_reflect::get_proxy(rt, proxy_obj).is_some() {
            let key = rt.value_to_prop_key(key_val);
            let parsed =
                crate::builtins::proxy_reflect::parse_property_descriptor(rt, realm, desc_val)?;
            let root_mark = rt.roots.len();
            rt.push_root(target_val);
            rt.push_root(parsed.value);
            rt.push_root(parsed.get);
            rt.push_root(parsed.set);
            let res = crate::builtins::proxy_reflect::proxy_define_property(
                rt, realm, proxy_obj, key, &parsed,
            );
            rt.pop_roots(root_mark);
            if !res? {
                return Err(VmError::TypeError(
                    "Proxy defineProperty trap returned false".into(),
                ));
            }
            return Ok(target_val);
        }
    }
    if let Some(host_id) = target_val.as_host_object() {
        let key = rt.value_to_prop_key(key_val);
        let parsed =
            crate::builtins::proxy_reflect::parse_property_descriptor(rt, realm, desc_val)?;
        let host_desc =
            crate::builtins::proxy_reflect::host_descriptor_from_prop_descriptor(&parsed);
        let root_mark = rt.roots.len();
        rt.push_root(target_val);
        rt.push_root(parsed.value);
        rt.push_root(parsed.get);
        rt.push_root(parsed.set);
        let res = rt.host_define_own_property(realm, host_id, key, &host_desc);
        rt.pop_roots(root_mark);
        if !res? {
            return Err(VmError::TypeError(
                "Cannot define property on host object".into(),
            ));
        }
        return Ok(target_val);
    }
    let Some(target) = ensure_backing_object(rt, realm, target_val) else {
        return Err(VmError::TypeError(
            "Object.defineProperty called on non-object".into(),
        ));
    };
    let Some(desc) = desc_val.as_object() else {
        return Err(VmError::TypeError(
            "property description must be an object".into(),
        ));
    };
    let key = rt.value_to_prop_key(key_val);

    let get_atom = AtomId::GET;
    let set_atom = rt.atoms.intern("set");
    let getter = rt.heap.get_property(desc, get_atom);
    let setter = rt.heap.get_property(desc, set_atom);
    if !getter.is_undefined() || !setter.is_undefined() {
        let g = if getter.is_undefined() {
            None
        } else {
            Some(getter)
        };
        let s = if setter.is_undefined() {
            None
        } else {
            Some(setter)
        };
        let mut flags = PropertyFlags::ACCESSOR;
        let e = rt.heap.get_property(desc, AtomId::ENUMERABLE);
        let c = rt.heap.get_property(desc, AtomId::CONFIGURABLE);
        if rt.is_truthy(e) {
            flags |= PropertyFlags::ENUMERABLE;
        }
        if rt.is_truthy(c) {
            flags |= PropertyFlags::CONFIGURABLE;
        }
        rt.heap
            .define_accessor_with_flags(target, key, g, s, PropertyFlags(flags));
        return Ok(target_val);
    }

    let val = rt.heap.get_property(desc, AtomId::VALUE);
    let mut flags = 0u8;
    let w = rt.heap.get_property(desc, AtomId::WRITABLE);
    let e = rt.heap.get_property(desc, AtomId::ENUMERABLE);
    let c = rt.heap.get_property(desc, AtomId::CONFIGURABLE);
    if rt.is_truthy(w) {
        flags |= PropertyFlags::WRITABLE;
    }
    if rt.is_truthy(e) {
        flags |= PropertyFlags::ENUMERABLE;
    }
    if rt.is_truthy(c) {
        flags |= PropertyFlags::CONFIGURABLE;
    }
    rt.heap
        .set_own_property_with_flags(target, key, val, PropertyFlags(flags));
    Ok(target_val)
}

fn object_get_own_property_descriptor(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let key_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let key = rt.value_to_prop_key(key_val);
    if let Some(proxy_obj) = target_val.as_object() {
        if crate::builtins::proxy_reflect::get_proxy(rt, proxy_obj).is_some() {
            return crate::builtins::proxy_reflect::proxy_get_own_property_descriptor(
                rt, realm, proxy_obj, key,
            );
        }
    }
    if let Some(host_id) = target_val.as_host_object() {
        let Some(desc) = rt.host_own_property_descriptor(realm, host_id, key)? else {
            return Ok(JsValue::UNDEFINED);
        };
        let root_mark = rt.roots.len();
        rt.push_root(target_val);
        for value in [desc.value, desc.get, desc.set].into_iter().flatten() {
            rt.push_root(value);
        }
        let res =
            crate::builtins::proxy_reflect::host_descriptor_to_js(rt, realm, host_id, key, &desc);
        rt.pop_roots(root_mark);
        return res;
    }
    if let Some(fn_id) = target_val.as_function() {
        if key == PropKey::Atom(AtomId::PROTOTYPE) && rt.function_has_own_prototype(fn_id) {
            let proto_obj = rt.ensure_function_prototype(realm, fn_id);
            return Ok(build_data_descriptor(
                rt,
                realm,
                JsValue::from_object(proto_obj),
                true,
                false,
                false,
            ));
        }
        if let Some(backing) = rt.heap.functions.get(fn_id.0).backing_object {
            if rt.heap.lookup_own_property_entry(backing, key).is_some() {
                return Ok(build_property_descriptor(rt, realm, backing, key));
            }
        }
        if key == PropKey::Atom(AtomId::NAME) {
            let func = rt.heap.functions.get(fn_id.0);
            if func.name_deleted {
                return Ok(JsValue::UNDEFINED);
            }
            let name_atom = func
                .name_override
                .or(rt.heap.protos[func.proto_id as usize].name);
            let name = name_atom
                .map(|a| rt.atoms.get(a).to_string())
                .unwrap_or_default();
            let value = rt.alloc_string_value(&name);
            return Ok(build_data_descriptor(rt, realm, value, false, false, true));
        }
        if key == PropKey::Atom(AtomId::LENGTH) {
            let func = rt.heap.functions.get(fn_id.0);
            if func.length_deleted {
                return Ok(JsValue::UNDEFINED);
            }
            let count = rt.heap.protos[func.proto_id as usize].function_length as i32;
            return Ok(build_data_descriptor(
                rt,
                realm,
                JsValue::from_int32(count),
                false,
                false,
                true,
            ));
        }
        return Ok(JsValue::UNDEFINED);
    }
    if let Some(nf_id) = target_val.as_native_fn() {
        let Some(entry) = rt.heap.native_fn(nf_id) else {
            return Ok(JsValue::UNDEFINED);
        };
        if let Some(backing) = entry.backing_object {
            if rt.heap.lookup_own_property_entry(backing, key).is_some() {
                return Ok(build_property_descriptor(rt, realm, backing, key));
            }
        }
        if key == PropKey::Atom(AtomId::NAME) {
            let name = rt.atoms.get(entry.name).to_string();
            let value = rt.alloc_string_value(&name);
            return Ok(build_data_descriptor(rt, realm, value, false, false, true));
        }
        if key == PropKey::Atom(AtomId::LENGTH) {
            return Ok(build_data_descriptor(
                rt,
                realm,
                JsValue::from_int32(0),
                false,
                false,
                true,
            ));
        }
        return Ok(JsValue::UNDEFINED);
    }
    let Some(target) = resolve_backing_object(rt, target_val) else {
        return Ok(JsValue::UNDEFINED);
    };
    Ok(build_property_descriptor(rt, realm, target, key))
}

fn build_data_descriptor(
    rt: &mut Runtime,
    realm: RealmId,
    value: JsValue,
    writable: bool,
    enumerable: bool,
    configurable: bool,
) -> JsValue {
    let proto = rt.realms[realm.0 as usize].object_proto;
    let desc = rt.heap.alloc_object(Some(proto));
    let root = rt.push_root(JsValue::from_object(desc));
    rt.push_root(value);
    rt.heap.set_own_property(desc, AtomId::VALUE, value);
    rt.heap
        .set_own_property(desc, AtomId::WRITABLE, JsValue::from_bool(writable));
    rt.heap
        .set_own_property(desc, AtomId::ENUMERABLE, JsValue::from_bool(enumerable));
    rt.heap
        .set_own_property(desc, AtomId::CONFIGURABLE, JsValue::from_bool(configurable));
    rt.pop_roots(root);
    JsValue::from_object(desc)
}

fn build_property_descriptor(
    rt: &mut Runtime,
    realm: RealmId,
    target: crate::arena::ObjectId,
    key: PropKey,
) -> JsValue {
    let shape = rt.heap.objects.get(target.0).shape;
    let Some(entry) = rt.heap.shapes.lookup_entry(shape, key) else {
        return JsValue::UNDEFINED;
    };
    let slots_id = rt.heap.objects.get(target.0).slots;
    let stored = rt.heap.prop_slots.get(slots_id.0).values[entry.offset as usize];
    let proto = rt.realms[realm.0 as usize].object_proto;
    let desc = rt.heap.alloc_object(Some(proto));
    let root = rt.push_root(JsValue::from_object(desc));
    if entry.flags.is_accessor() {
        let pair = *rt.heap.accessors.get(stored.as_accessor().unwrap().0);
        let set_atom = rt.atoms.intern("set");
        rt.heap.set_own_property(desc, AtomId::GET, pair.getter);
        rt.heap.set_own_property(desc, set_atom, pair.setter);
    } else {
        rt.heap.set_own_property(desc, AtomId::VALUE, stored);
        rt.heap.set_own_property(
            desc,
            AtomId::WRITABLE,
            JsValue::from_bool(entry.flags.is_writable()),
        );
    }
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
    rt.pop_roots(root);
    JsValue::from_object(desc)
}

fn object_get_own_property_descriptors(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if target_val.is_nullish() {
        return Err(VmError::TypeError(
            "cannot convert undefined or null to object".into(),
        ));
    }
    let proto = rt.realms[realm.0 as usize].object_proto;
    let out = rt.heap.alloc_object(Some(proto));
    let out_val = JsValue::from_object(out);
    let root = rt.push_root(target_val);
    rt.push_root(out_val);
    if let Some(proxy_obj) = target_val.as_object() {
        if crate::builtins::proxy_reflect::get_proxy(rt, proxy_obj).is_some() {
            let keys = crate::builtins::proxy_reflect::proxy_own_keys(rt, realm, proxy_obj)?;
            for k in keys {
                rt.push_root(k);
                let key = rt.value_to_prop_key(k);
                let desc = crate::builtins::proxy_reflect::proxy_get_own_property_descriptor(
                    rt, realm, proxy_obj, key,
                )?;
                if !desc.is_undefined() {
                    rt.push_root(desc);
                    rt.heap.set_own_property_key(out, key, desc);
                }
            }
            rt.pop_roots(root);
            return Ok(out_val);
        }
    }
    if let Some(host_id) = target_val.as_host_object() {
        let res = (|| -> Result<JsValue, VmError> {
            let keys = rt.host_own_keys(realm, host_id)?;
            for key in &keys {
                if let PropKey::Symbol(sym) = key {
                    rt.push_root(JsValue::from_symbol(*sym));
                }
            }
            for key in keys {
                let Some(desc) = rt.host_own_property_descriptor(realm, host_id, key)? else {
                    continue;
                };
                for value in [desc.value, desc.get, desc.set].into_iter().flatten() {
                    rt.push_root(value);
                }
                let desc_js = crate::builtins::proxy_reflect::host_descriptor_to_js(
                    rt, realm, host_id, key, &desc,
                )?;
                rt.push_root(desc_js);
                rt.heap.set_own_property_key(out, key, desc_js);
            }
            Ok(out_val)
        })();
        rt.pop_roots(root);
        return res;
    }
    if let Some(target) = resolve_backing_object(rt, target_val) {
        let atoms = rt.heap.own_all_atoms(target);
        for a in atoms {
            if rt.atoms.get(a).starts_with('\0') {
                continue;
            }
            let desc = build_property_descriptor(rt, realm, target, a.into());
            if !desc.is_undefined() {
                rt.heap.set_own_property_key(out, a.into(), desc);
            }
        }
        let syms = rt.heap.own_symbol_keys(target);
        for s in syms {
            let desc = build_property_descriptor(rt, realm, target, s.into());
            if !desc.is_undefined() {
                rt.heap.set_own_property_key(out, s.into(), desc);
            }
        }
    }
    rt.pop_roots(root);
    Ok(out_val)
}

fn object_get_prototype_of(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if let Some(obj) = val.as_object() {
        if crate::builtins::proxy_reflect::get_proxy(rt, obj).is_some() {
            return crate::builtins::proxy_reflect::proxy_get_proto(rt, realm, obj);
        }
        let shape = rt.heap.objects.get(obj.0).shape;
        return Ok(rt
            .heap
            .shapes
            .get(shape)
            .prototype
            .map(JsValue::from_object)
            .unwrap_or(JsValue::NULL));
    }
    if let Some(host_id) = val.as_host_object() {
        return Ok(rt
            .host_prototype(realm, host_id)
            .map(JsValue::from_object)
            .unwrap_or(JsValue::NULL));
    }
    if val.is_function() || val.is_native_fn() {
        let backing = if let Some(fid) = val.as_function() {
            rt.heap.functions.get(fid.0).backing_object
        } else if let Some(nf_id) = val.as_native_fn() {
            rt.heap.native_fns[nf_id.0 as usize].backing_object
        } else {
            None
        };
        let obj_proto = rt.realms[realm.0 as usize].object_proto;
        let fn_proto = rt.realms[realm.0 as usize].function_proto;
        if let Some(b) = backing {
            let shape = rt.heap.objects.get(b.0).shape;
            if let Some(proto_obj) = rt.heap.shapes.get(shape).prototype {
                if let Some(fn_val) = rt.find_fn_by_backing(proto_obj) {
                    return Ok(fn_val);
                }
                if proto_obj != obj_proto {
                    return Ok(JsValue::from_object(proto_obj));
                }
            }
        }
        return Ok(JsValue::from_object(fn_proto));
    }
    if let Some(arr_id) = val.as_array() {
        if let Some(props) = rt.heap.arrays.get(arr_id.0).props {
            let shape = rt.heap.objects.get(props.0).shape;
            return Ok(rt
                .heap
                .shapes
                .get(shape)
                .prototype
                .map(JsValue::from_object)
                .unwrap_or(JsValue::NULL));
        }
        return Ok(JsValue::from_object(
            rt.realms[realm.0 as usize].array_proto,
        ));
    }
    if val.is_string() {
        return Ok(JsValue::from_object(
            rt.realms[realm.0 as usize].string_proto,
        ));
    }
    Ok(JsValue::NULL)
}

fn object_set_prototype_of(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let Some(target) = ensure_backing_object(rt, realm, target_val) else {
        return Err(VmError::TypeError(
            "Object.setPrototypeOf called on non-object".into(),
        ));
    };
    let proto_val = args.get(1).copied().unwrap_or(JsValue::NULL);
    let new_proto = if proto_val.is_null() {
        None
    } else if let Some(p) = proto_val.as_object() {
        Some(p)
    } else if let Some(p) = ensure_backing_object(rt, realm, proto_val) {
        Some(p)
    } else {
        return Err(VmError::TypeError(
            "prototype must be an object or null".into(),
        ));
    };
    if crate::builtins::proxy_reflect::get_proxy(rt, target).is_some() {
        let ok = crate::builtins::proxy_reflect::proxy_set_proto(rt, realm, target, proto_val)?;
        if !ok {
            return Err(VmError::TypeError(
                "setPrototypeOf trap returned false".into(),
            ));
        }
        return Ok(target_val);
    }
    rt.heap.set_object_prototype(target, new_proto);
    Ok(target_val)
}

fn object_freeze(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if let Some(obj) = val.as_object() {
        rt.heap.freeze_object(obj);
    } else if let Some(arr) = val.as_array() {
        rt.heap.arrays.get_mut(arr.0).frozen = true;
        if let Some(p) = rt.heap.arrays.get(arr.0).props {
            rt.heap.freeze_object(p);
        }
    }
    Ok(val)
}

fn object_is_frozen(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if let Some(obj) = val.as_object() {
        return Ok(JsValue::from_bool(rt.heap.is_frozen(obj)));
    }
    if let Some(arr) = val.as_array() {
        return Ok(JsValue::from_bool(rt.heap.arrays.get(arr.0).frozen));
    }
    Ok(JsValue::TRUE)
}

fn object_is(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let a = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let b = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    if a.is_number() && b.is_number() {
        let x = a.as_number().unwrap();
        let y = b.as_number().unwrap();
        if x.is_nan() && y.is_nan() {
            return Ok(JsValue::TRUE);
        }
        if x == 0.0 && y == 0.0 {
            return Ok(JsValue::from_bool(
                x.is_sign_positive() == y.is_sign_positive(),
            ));
        }
        return Ok(JsValue::from_bool(x == y));
    }
    Ok(JsValue::from_bool(rt.strict_eq(a, b)))
}

fn object_has_own(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let key_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let key: PropKey = rt.value_to_prop_key(key_val);
    if let Some(obj) = resolve_backing_object(rt, target) {
        let shape = rt.heap.objects.get(obj.0).shape;
        return Ok(JsValue::from_bool(
            rt.heap.shapes.lookup_entry(shape, key).is_some(),
        ));
    }
    if let Some(host_id) = target.as_host_object() {
        return Ok(JsValue::from_bool(
            rt.host_has_own_property(realm, host_id, key)?,
        ));
    }
    Ok(JsValue::FALSE)
}

fn object_from_entries(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    let out = rt.heap.alloc_object(Some(obj_proto));
    let out_val = JsValue::from_object(out);
    let src = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let root = rt.push_root(out_val);
    let items = rt.collect_iterable(realm, src)?;
    for &it in &items {
        rt.push_root(it);
    }
    for item in items {
        if let Some(pair_id) = item.as_array() {
            let els = rt.heap.arrays.get(pair_id.0).elements.clone();
            let k = rt.value_to_prop_key(els.first().copied().unwrap_or(JsValue::UNDEFINED));
            let v = els.get(1).copied().unwrap_or(JsValue::UNDEFINED);
            rt.heap.set_own_property_key(out, k, v);
        } else if let Some(pair_obj) = item.as_object() {
            let k_atom = rt.atoms.intern("0");
            let v_atom = rt.atoms.intern("1");
            let kv = rt.get_object_prop_with_getter(realm, pair_obj, k_atom.into())?;
            let vv = rt.get_object_prop_with_getter(realm, pair_obj, v_atom.into())?;
            let k = rt.value_to_prop_key(kv);
            rt.heap.set_own_property_key(out, k, vv);
        }
    }
    rt.pop_roots(root);
    Ok(out_val)
}

fn object_group_by(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let iterable = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let cb = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "Object.groupBy callback must be a function".into(),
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
    let out = rt.heap.alloc_object(None);
    let out_val = JsValue::from_object(out);
    rt.push_root(out_val);
    for (i, item) in items.into_iter().enumerate() {
        let key_val = match rt.call_value(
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
        let key = rt.value_to_prop_key(key_val);
        let existing = rt.heap.get_property_key(out, key);
        if let Some(arr_id) = existing.as_array() {
            rt.heap.write_barrier(item);
            rt.heap.arrays.get_mut(arr_id.0).elements.push(item);
        } else {
            let arr = rt.heap.alloc_array(vec![item]);
            let arr_val = JsValue::from_array(arr);
            rt.push_root(arr_val);
            rt.heap.set_own_property_key(out, key, arr_val);
        }
    }
    rt.pop_roots(root);
    Ok(out_val)
}

fn object_define_properties(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let props_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let root = rt.push_root(target_val);
    let res = (|| -> Result<JsValue, VmError> {
        if let Some(props_obj) = props_val.as_object() {
            let atoms = rt.heap.own_enumerable_atoms(props_obj);
            for a in atoms {
                let desc = rt.get_object_prop_with_getter(realm, props_obj, a.into())?;
                let key_s = rt.atoms.get(a).to_string();
                let key_val = rt.alloc_string_value(&key_s);
                rt.push_root(key_val);
                object_define_property(
                    rt,
                    realm,
                    JsValue::UNDEFINED,
                    &[target_val, key_val, desc],
                )?;
            }
        } else if let Some(host_id) = props_val.as_host_object() {
            let keys = rt.host_enumerable_own_keys(realm, host_id, true)?;
            for key in keys {
                let item_mark = rt.roots.len();
                if let PropKey::Symbol(sym) = key {
                    rt.push_root(JsValue::from_symbol(sym));
                }
                let desc = rt.host_get_prop(realm, host_id, key)?;
                rt.push_root(desc);
                let key_val = rt.prop_key_to_value(key);
                rt.push_root(key_val);
                let define = object_define_property(
                    rt,
                    realm,
                    JsValue::UNDEFINED,
                    &[target_val, key_val, desc],
                );
                rt.pop_roots(item_mark);
                define?;
            }
        } else {
            return Err(VmError::TypeError("properties must be an object".into()));
        }
        Ok(target_val)
    })();
    rt.pop_roots(root);
    res
}

fn object_get_own_property_names(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let mut names = Vec::new();
    let root_mark = rt.push_root(target);
    if let Some(host_id) = target.as_host_object() {
        let res = (|| -> Result<JsValue, VmError> {
            let keys = rt.host_own_keys(realm, host_id)?;
            for key in &keys {
                if let PropKey::Symbol(sym) = key {
                    rt.push_root(JsValue::from_symbol(*sym));
                }
            }
            for key in keys {
                if matches!(key, PropKey::Symbol(_)) {
                    continue;
                }
                let k = rt.prop_key_to_value(key);
                rt.push_root(k);
                names.push(k);
            }
            Ok(JsValue::from_array(rt.heap.alloc_array(names)))
        })();
        rt.pop_roots(root_mark);
        return res;
    }
    if let Some(obj) = target.as_object() {
        if crate::builtins::proxy_reflect::get_proxy(rt, obj).is_some() {
            let all = proxy_filtered_own_keys(rt, realm, obj, false)?;
            for k in all {
                rt.push_root(k);
                names.push(k);
            }
            let arr = JsValue::from_array(rt.heap.alloc_array(names));
            rt.pop_roots(root_mark);
            return Ok(arr);
        }
        let atoms = rt.heap.own_all_atoms(obj);
        for a in atoms {
            if rt.atoms.get(a).starts_with('\0') {
                continue;
            }
            let s = rt.atoms.get(a).to_string();
            let k = rt.alloc_string_value(&s);
            rt.push_root(k);
            names.push(k);
        }
    } else if let Some(arr) = target.as_array() {
        let len = rt.heap.arrays.get(arr.0).elements.len();
        for i in 0..len {
            let s = i.to_string();
            let k = rt.alloc_string_value(&s);
            rt.push_root(k);
            names.push(k);
        }
        names.push(JsValue::try_from_inline_ascii("length").unwrap());
        if let Some(p) = rt.heap.arrays.get(arr.0).props {
            let atoms = rt.heap.own_all_atoms(p);
            for a in atoms {
                if rt.atoms.get(a).starts_with('\0') {
                    continue;
                }
                let s = rt.atoms.get(a).to_string();
                let k = rt.alloc_string_value(&s);
                rt.push_root(k);
                names.push(k);
            }
        }
    }
    let arr = JsValue::from_array(rt.heap.alloc_array(names));
    rt.pop_roots(root_mark);
    Ok(arr)
}

fn object_get_own_property_symbols(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let mut syms = Vec::new();
    if let Some(host_id) = target.as_host_object() {
        let root_mark = rt.push_root(target);
        let res = (|| -> Result<JsValue, VmError> {
            let keys = rt.host_own_keys(realm, host_id)?;
            for key in keys {
                if let PropKey::Symbol(sym) = key {
                    let value = JsValue::from_symbol(sym);
                    rt.push_root(value);
                    syms.push(value);
                }
            }
            Ok(JsValue::from_array(rt.heap.alloc_array(syms)))
        })();
        rt.pop_roots(root_mark);
        return res;
    }
    if let Some(obj) = target.as_object() {
        if crate::builtins::proxy_reflect::get_proxy(rt, obj).is_some() {
            let root_mark = rt.push_root(target);
            let all = proxy_filtered_own_keys(rt, realm, obj, true)?;
            for k in all {
                rt.push_root(k);
                syms.push(k);
            }
            let arr = JsValue::from_array(rt.heap.alloc_array(syms));
            rt.pop_roots(root_mark);
            return Ok(arr);
        }
        for s in rt.heap.own_symbol_keys(obj) {
            syms.push(JsValue::from_symbol(s));
        }
    }
    Ok(JsValue::from_array(rt.heap.alloc_array(syms)))
}

fn object_seal(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if let Some(obj) = val.as_object() {
        rt.heap.seal_object(obj);
    } else if let Some(arr) = val.as_array() {
        rt.heap.arrays.get_mut(arr.0).frozen = true;
        if let Some(p) = rt.heap.arrays.get(arr.0).props {
            rt.heap.seal_object(p);
        }
    }
    Ok(val)
}

fn object_is_sealed(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if let Some(obj) = val.as_object() {
        return Ok(JsValue::from_bool(rt.heap.is_sealed(obj)));
    }
    if let Some(arr) = val.as_array() {
        return Ok(JsValue::from_bool(rt.heap.arrays.get(arr.0).frozen));
    }
    Ok(JsValue::TRUE)
}

fn object_prevent_extensions(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if let Some(obj) = val.as_object() {
        if crate::builtins::proxy_reflect::get_proxy(rt, obj).is_some() {
            let ok = crate::builtins::proxy_reflect::proxy_prevent_extensions(rt, realm, obj)?;
            if !ok {
                return Err(VmError::TypeError(
                    "Proxy preventExtensions trap returned false".into(),
                ));
            }
            return Ok(val);
        }
        rt.heap.prevent_extensions(obj);
    } else if let Some(arr) = val.as_array() {
        rt.heap.arrays.get_mut(arr.0).frozen = true;
        if let Some(p) = rt.heap.arrays.get(arr.0).props {
            rt.heap.prevent_extensions(p);
        }
    } else if let Some(host_id) = val.as_host_object() {
        if !rt.host_prevent_extensions(host_id) {
            return Err(VmError::TypeError(
                "Cannot prevent extensions on host object".into(),
            ));
        }
    }
    Ok(val)
}

fn object_is_extensible(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if let Some(obj) = val.as_object() {
        if crate::builtins::proxy_reflect::get_proxy(rt, obj).is_some() {
            return Ok(JsValue::from_bool(
                crate::builtins::proxy_reflect::proxy_is_extensible(rt, realm, obj)?,
            ));
        }
        return Ok(JsValue::from_bool(rt.heap.is_extensible(obj)));
    }
    if let Some(arr) = val.as_array() {
        return Ok(JsValue::from_bool(!rt.heap.arrays.get(arr.0).frozen));
    }
    if let Some(host_id) = val.as_host_object() {
        return Ok(JsValue::from_bool(rt.host_is_extensible(host_id)));
    }
    Ok(JsValue::FALSE)
}
