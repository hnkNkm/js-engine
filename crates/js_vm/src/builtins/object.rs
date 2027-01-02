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
    define_method(rt, obj_proto, "__defineGetter__", proto_define_getter);
    define_method(rt, obj_proto, "__defineSetter__", proto_define_setter);
    define_method(rt, obj_proto, "__lookupGetter__", proto_lookup_getter);
    define_method(rt, obj_proto, "__lookupSetter__", proto_lookup_setter);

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
            if Runtime::is_object_like(v) {
                return Ok(v);
            }
            if v.is_string() {
                return rt.construct_string_wrapper(realm, &[v]);
            }
            let realm_data = &rt.realms[realm.0 as usize];
            let proto = if v.is_number() {
                realm_data.number_proto
            } else if v.is_bool() {
                realm_data.boolean_proto
            } else if v.is_symbol() {
                realm_data.symbol_proto
            } else if v.is_bigint() {
                realm_data.bigint_proto
            } else {
                realm_data.object_proto
            };
            return Ok(rt.alloc_primitive_wrapper(realm, proto, v));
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
    if this.is_nullish() {
        return Err(VmError::TypeError(
            "cannot convert undefined or null to object".into(),
        ));
    }
    let key_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let key = rt.value_to_prop_key(key_val);
    let exists = crate::builtins::proxy_reflect::target_own_desc(rt, realm, this, key)?.is_some();
    Ok(JsValue::from_bool(exists))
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
            let units = crate::string::js_string_utf16(rt, tag_val).unwrap_or_default();
            let mut out: Vec<u16> = "[object ".encode_utf16().collect();
            out.extend_from_slice(&units);
            out.push(u16::from(b']'));
            return Ok(crate::string::alloc_js_string_utf16(rt, &out));
        }
        if rt.string_wrapper_value(obj_id).is_some() {
            return Ok(rt.alloc_string_value("[object String]"));
        }
        if let Some(prim) = rt.primitive_wrapper_value(obj_id) {
            let label = if prim.is_number() {
                "[object Number]"
            } else if prim.is_bool() {
                "[object Boolean]"
            } else if prim.is_symbol() {
                "[object Symbol]"
            } else if prim.is_bigint() {
                "[object BigInt]"
            } else {
                "[object Object]"
            };
            return Ok(rt.alloc_string_value(label));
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
                crate::heap::ExoticData::FinalizationRegistry(_) => "[object FinalizationRegistry]",
                crate::heap::ExoticData::ArrayBuffer(_) => "[object ArrayBuffer]",
                crate::heap::ExoticData::SharedArrayBuffer(_) => "[object SharedArrayBuffer]",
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
    if this.is_nullish() {
        return Err(VmError::TypeError(
            "cannot convert undefined or null to object".into(),
        ));
    }
    let key = rt.value_to_prop_key(args.first().copied().unwrap_or(JsValue::UNDEFINED));
    let enumerable = crate::builtins::proxy_reflect::target_own_desc(rt, realm, this, key)?
        .is_some_and(|desc| desc.enumerable);
    Ok(JsValue::from_bool(enumerable))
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

fn legacy_define_accessor(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
    is_get: bool,
) -> Result<JsValue, VmError> {
    if this.is_nullish() {
        return Err(VmError::TypeError(
            "cannot convert undefined or null to object".into(),
        ));
    }
    let func = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    if !rt.is_callable_value(func) {
        return Err(VmError::TypeError(if is_get {
            "__defineGetter__ requires a function".into()
        } else {
            "__defineSetter__ requires a function".into()
        }));
    }
    let key_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let key = rt.value_to_prop_key(key_val);
    // Primitive receivers are boxed into an ephemeral wrapper; the definition
    // is not observable afterwards.
    if !Runtime::is_object_like(this) {
        return Ok(JsValue::UNDEFINED);
    }
    let desc = crate::builtins::proxy_reflect::PropDescriptor {
        has_value: false,
        value: JsValue::UNDEFINED,
        has_writable: false,
        writable: false,
        has_get: is_get,
        get: if is_get { func } else { JsValue::UNDEFINED },
        has_set: !is_get,
        set: if is_get { JsValue::UNDEFINED } else { func },
        has_enumerable: true,
        enumerable: true,
        has_configurable: true,
        configurable: true,
    };
    let ok =
        crate::builtins::proxy_reflect::define_property_on_target(rt, realm, this, key, &desc)?;
    if !ok {
        return Err(VmError::TypeError(
            "Cannot define property on object".into(),
        ));
    }
    Ok(JsValue::UNDEFINED)
}

fn proto_define_getter(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    legacy_define_accessor(rt, realm, this, args, true)
}

fn proto_define_setter(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    legacy_define_accessor(rt, realm, this, args, false)
}

fn legacy_lookup_accessor(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
    is_get: bool,
) -> Result<JsValue, VmError> {
    if this.is_nullish() {
        return Err(VmError::TypeError(
            "cannot convert undefined or null to object".into(),
        ));
    }
    let key_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let key = rt.value_to_prop_key(key_val);
    let realm_data = &rt.realms[realm.0 as usize];
    let mut current = if this.is_number() {
        JsValue::from_object(realm_data.number_proto)
    } else if this.is_bool() {
        JsValue::from_object(realm_data.boolean_proto)
    } else if this.is_symbol() {
        JsValue::from_object(realm_data.symbol_proto)
    } else if this.is_bigint() {
        JsValue::from_object(realm_data.bigint_proto)
    } else {
        this
    };
    let mut hops = 0usize;
    while !current.is_nullish() {
        if let Some(desc) =
            crate::builtins::proxy_reflect::target_own_desc(rt, realm, current, key)?
        {
            return Ok(if is_get {
                if desc.has_get {
                    desc.get
                } else {
                    JsValue::UNDEFINED
                }
            } else if desc.has_set {
                desc.set
            } else {
                JsValue::UNDEFINED
            });
        }
        if hops > 1024 {
            break;
        }
        current = object_get_prototype_of(rt, realm, JsValue::UNDEFINED, &[current])?;
        hops += 1;
    }
    Ok(JsValue::UNDEFINED)
}

fn proto_lookup_getter(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    legacy_lookup_accessor(rt, realm, this, args, true)
}

fn proto_lookup_setter(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    legacy_lookup_accessor(rt, realm, this, args, false)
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
        if this.is_string() {
            return Ok(this);
        }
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

fn shared_own_keys(
    rt: &mut Runtime,
    realm: RealmId,
    target: JsValue,
) -> Result<Vec<JsValue>, VmError> {
    let keys = crate::builtins::proxy_reflect::own_property_keys(rt, realm, target)?;
    for &k in &keys {
        rt.push_root(k);
    }
    Ok(keys)
}

fn object_keys(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if target.is_nullish() {
        return Err(VmError::TypeError(
            "cannot convert undefined or null to object".into(),
        ));
    }
    let root_mark = rt.push_root(target);
    let keys = shared_own_keys(rt, realm, target)?;
    let mut out_keys = Vec::new();
    for k in keys {
        if k.is_symbol() {
            continue;
        }
        let key = rt.value_to_prop_key(k);
        if let Some(desc) = crate::builtins::proxy_reflect::target_own_desc(rt, realm, target, key)?
        {
            if desc.enumerable {
                out_keys.push(k);
            }
        }
    }
    let _ = rt.gc_safepoint();
    let arr = JsValue::from_array(rt.heap.alloc_array(out_keys));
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
    if target.is_nullish() {
        return Err(VmError::TypeError(
            "cannot convert undefined or null to object".into(),
        ));
    }
    let root_mark = rt.push_root(target);
    let keys = shared_own_keys(rt, realm, target)?;
    let mut values = Vec::new();
    for k in keys {
        if k.is_symbol() {
            continue;
        }
        let key = rt.value_to_prop_key(k);
        if let Some(desc) = crate::builtins::proxy_reflect::target_own_desc(rt, realm, target, key)?
        {
            if desc.enumerable {
                let v = rt.get_value_prop_with_getter_key(realm, target, key)?;
                rt.push_root(v);
                values.push(v);
            }
        }
    }
    let _ = rt.gc_safepoint();
    let arr = JsValue::from_array(rt.heap.alloc_array(values));
    rt.pop_roots(root_mark);
    Ok(arr)
}

fn object_entries(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if target.is_nullish() {
        return Err(VmError::TypeError(
            "cannot convert undefined or null to object".into(),
        ));
    }
    let root_mark = rt.push_root(target);
    let keys = shared_own_keys(rt, realm, target)?;
    let mut entries = Vec::new();
    for k in keys {
        if k.is_symbol() {
            continue;
        }
        let key = rt.value_to_prop_key(k);
        if let Some(desc) = crate::builtins::proxy_reflect::target_own_desc(rt, realm, target, key)?
        {
            if desc.enumerable {
                let v = rt.get_value_prop_with_getter_key(realm, target, key)?;
                rt.push_root(v);
                let pair = JsValue::from_array(rt.heap.alloc_array(vec![k, v]));
                rt.push_root(pair);
                entries.push(pair);
            }
        }
    }
    let _ = rt.gc_safepoint();
    let arr = JsValue::from_array(rt.heap.alloc_array(entries));
    rt.pop_roots(root_mark);
    Ok(arr)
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
    if target_val.is_nullish() {
        return Err(VmError::TypeError(
            "Object.defineProperty called on non-object".into(),
        ));
    }
    let parsed = crate::builtins::proxy_reflect::parse_property_descriptor(rt, realm, desc_val)?;
    let key = rt.value_to_prop_key(key_val);
    let root_mark = rt.roots.len();
    rt.push_root(target_val);
    rt.push_root(parsed.value);
    rt.push_root(parsed.get);
    rt.push_root(parsed.set);
    let res = crate::builtins::proxy_reflect::define_property_on_target(
        rt, realm, target_val, key, &parsed,
    );
    rt.pop_roots(root_mark);
    if !res? {
        return Err(VmError::TypeError(
            "Object.defineProperty called on non-object or failed to define property".into(),
        ));
    }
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
    if target_val.is_nullish() {
        return Err(VmError::TypeError(
            "cannot convert undefined or null to object".into(),
        ));
    }
    let key = rt.value_to_prop_key(key_val);
    let root_mark = rt.roots.len();
    rt.push_root(target_val);
    rt.push_root(key_val);
    let desc = crate::builtins::proxy_reflect::target_own_desc(rt, realm, target_val, key);
    let result = match desc {
        Ok(Some(desc)) => Ok(crate::builtins::proxy_reflect::descriptor_to_js(
            rt, realm, &desc,
        )),
        Ok(None) => Ok(JsValue::UNDEFINED),
        Err(err) => Err(err),
    };
    rt.pop_roots(root_mark);
    result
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
    let keys = shared_own_keys(rt, realm, target_val)?;
    for k in keys {
        let key = rt.value_to_prop_key(k);
        let Some(desc) =
            crate::builtins::proxy_reflect::target_own_desc(rt, realm, target_val, key)?
        else {
            continue;
        };
        let desc_val = crate::builtins::proxy_reflect::descriptor_to_js(rt, realm, &desc);
        rt.push_root(desc_val);
        rt.heap.set_own_property_key(out, key, desc_val);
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
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if let Some(obj) = val.as_object() {
        if rt.is_module_namespace(realm, obj) {
            return Err(VmError::TypeError("Cannot freeze module namespace".into()));
        }
        rt.heap.freeze_object(obj);
    } else if let Some(arr) = val.as_array() {
        rt.heap.arrays.get_mut(arr.0).frozen = true;
        if let Some(p) = rt.heap.arrays.get(arr.0).props {
            rt.heap.freeze_object(p);
        }
    } else if let Some(host_id) = val.as_host_object() {
        if !rt.host_freeze(realm, host_id)? {
            return Err(VmError::TypeError("Cannot freeze object".into()));
        }
    }
    Ok(val)
}

fn object_is_frozen(
    rt: &mut Runtime,
    realm: RealmId,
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
    if let Some(host_id) = val.as_host_object() {
        return Ok(JsValue::from_bool(rt.host_is_frozen(realm, host_id)?));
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
    if target.is_nullish() {
        return Err(VmError::TypeError(
            "cannot convert undefined or null to object".into(),
        ));
    }
    let key_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let key: PropKey = rt.value_to_prop_key(key_val);
    let exists = crate::builtins::proxy_reflect::target_own_desc(rt, realm, target, key)?.is_some();
    Ok(JsValue::from_bool(exists))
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
    if target.is_nullish() {
        return Err(VmError::TypeError(
            "cannot convert undefined or null to object".into(),
        ));
    }
    let root_mark = rt.push_root(target);
    let keys = shared_own_keys(rt, realm, target)?;
    let mut names = Vec::new();
    for k in keys {
        if !k.is_symbol() {
            names.push(k);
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
    if target.is_nullish() {
        return Err(VmError::TypeError(
            "cannot convert undefined or null to object".into(),
        ));
    }
    let root_mark = rt.push_root(target);
    let keys = shared_own_keys(rt, realm, target)?;
    let mut syms = Vec::new();
    for k in keys {
        if k.is_symbol() {
            syms.push(k);
        }
    }
    let arr = JsValue::from_array(rt.heap.alloc_array(syms));
    rt.pop_roots(root_mark);
    Ok(arr)
}

fn object_seal(
    rt: &mut Runtime,
    realm: RealmId,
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
    } else if let Some(host_id) = val.as_host_object() {
        if !rt.host_seal(realm, host_id)? {
            return Err(VmError::TypeError("Cannot seal object".into()));
        }
    }
    Ok(val)
}

fn object_is_sealed(
    rt: &mut Runtime,
    realm: RealmId,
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
    if let Some(host_id) = val.as_host_object() {
        return Ok(JsValue::from_bool(rt.host_is_sealed(realm, host_id)?));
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
    if let Some(fid) = val.as_function() {
        if let Some(backing) = rt.heap.functions.get(fid.0).backing_object {
            return Ok(JsValue::from_bool(rt.heap.is_extensible(backing)));
        }
        return Ok(JsValue::TRUE);
    }
    if let Some(nid) = val.as_native_fn() {
        if let Some(backing) = rt.heap.native_fn(nid).and_then(|e| e.backing_object) {
            return Ok(JsValue::from_bool(rt.heap.is_extensible(backing)));
        }
        return Ok(JsValue::TRUE);
    }
    if let Some(host_id) = val.as_host_object() {
        return Ok(JsValue::from_bool(rt.host_is_extensible(host_id)));
    }
    Ok(JsValue::FALSE)
}
