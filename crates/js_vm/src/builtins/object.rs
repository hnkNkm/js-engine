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
    define_method(rt, obj_proto, "toString", proto_to_string);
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
    define_method(rt, backing, "assign", object_assign);
    define_method(rt, backing, "defineProperty", object_define_property);
    define_method(
        rt,
        backing,
        "getOwnPropertyDescriptor",
        object_get_own_property_descriptor,
    );
    define_method(rt, backing, "getPrototypeOf", object_get_prototype_of);
    define_method(rt, backing, "setPrototypeOf", object_set_prototype_of);
    define_method(rt, backing, "freeze", object_freeze);
    define_method(rt, backing, "isFrozen", object_is_frozen);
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
    _realm: RealmId,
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
    Ok(JsValue::FALSE)
}

fn proto_to_string(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let label = if this.is_undefined() {
        "[object Undefined]"
    } else if this.is_null() {
        "[object Null]"
    } else if this.is_array() {
        "[object Array]"
    } else if this.is_function() {
        "[object Function]"
    } else if this.is_string() {
        "[object String]"
    } else if this.is_number() {
        "[object Number]"
    } else if this.is_bool() {
        "[object Boolean]"
    } else {
        "[object Object]"
    };
    Ok(rt.alloc_string_value(label))
}

fn proto_value_of(
    _rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(this)
}

fn object_create(
    rt: &mut Runtime,
    _realm: RealmId,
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
    Ok(JsValue::from_object(obj))
}

fn object_keys(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let mut keys = Vec::new();
    if let Some(obj) = target.as_object() {
        let atoms = rt.heap.own_enumerable_atoms(obj);
        for a in atoms {
            let s = rt.atoms.get(a).to_string();
            keys.push(rt.alloc_string_value(&s));
        }
    } else if let Some(arr) = target.as_array() {
        let len = rt.heap.arrays.get(arr.0).elements.len();
        for i in 0..len {
            let s = i.to_string();
            keys.push(rt.alloc_string_value(&s));
        }
    }
    rt.gc_safepoint()?;
    Ok(JsValue::from_array(rt.heap.alloc_array(keys)))
}

fn object_values(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let mut values = Vec::new();
    if let Some(obj) = target.as_object() {
        let atoms = rt.heap.own_enumerable_atoms(obj);
        let root_mark = rt.push_root(target);
        for a in atoms {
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
    if let Some(obj) = target.as_object() {
        let atoms = rt.heap.own_enumerable_atoms(obj);
        for a in atoms {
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

fn object_assign(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(&target_val) = args.first() else {
        return Err(VmError::TypeError("cannot convert undefined to object".into()));
    };
    let Some(target) = target_val.as_object() else {
        return Err(VmError::TypeError("Object.assign target must be an object".into()));
    };
    let root_mark = rt.push_root(target_val);
    for &src_val in &args[1..] {
        if let Some(src) = src_val.as_object() {
            let atoms = rt.heap.own_enumerable_atoms(src);
            for a in atoms {
                let v = rt.get_object_prop_with_getter(realm, src, a.into())?;
                rt.heap.set_own_property(target, a, v);
            }
        }
    }
    rt.pop_roots(root_mark);
    Ok(target_val)
}

fn object_define_property(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let Some(target) = target_val.as_object() else {
        return Err(VmError::TypeError("Object.defineProperty called on non-object".into()));
    };
    let key_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let desc_val = args.get(2).copied().unwrap_or(JsValue::UNDEFINED);
    let Some(desc) = desc_val.as_object() else {
        return Err(VmError::TypeError("property description must be an object".into()));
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
        rt.heap.define_accessor(target, key, g, s);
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
    let Some(target) = target_val.as_object() else {
        return Ok(JsValue::UNDEFINED);
    };
    let key_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let key = rt.value_to_prop_key(key_val);
    let shape = rt.heap.objects.get(target.0).shape;
    let Some(entry) = rt.heap.shapes.lookup_entry(shape, key) else {
        return Ok(JsValue::UNDEFINED);
    };
    let slots_id = rt.heap.objects.get(target.0).slots;
    let stored = rt.heap.prop_slots.get(slots_id.0).values[entry.offset as usize];
    let proto = rt.realms[realm.0 as usize].object_proto;
    let desc = rt.heap.alloc_object(Some(proto));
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
    Ok(JsValue::from_object(desc))
}

fn object_get_prototype_of(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if let Some(obj) = val.as_object() {
        let shape = rt.heap.objects.get(obj.0).shape;
        return Ok(rt
            .heap
            .shapes
            .get(shape)
            .prototype
            .map(JsValue::from_object)
            .unwrap_or(JsValue::NULL));
    }
    if val.is_array() {
        return Ok(JsValue::from_object(rt.realms[realm.0 as usize].array_proto));
    }
    if val.is_string() {
        return Ok(JsValue::from_object(rt.realms[realm.0 as usize].string_proto));
    }
    Ok(JsValue::NULL)
}

fn object_set_prototype_of(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let Some(target) = target_val.as_object() else {
        return Err(VmError::TypeError("Object.setPrototypeOf called on non-object".into()));
    };
    let proto = match args.get(1).copied().unwrap_or(JsValue::NULL) {
        v if v.is_null() => None,
        v if v.is_object() => v.as_object(),
        _ => return Err(VmError::TypeError("prototype must be an object or null".into())),
    };
    let cur_shape = rt.heap.objects.get(target.0).shape;
    let next_shape = rt.heap.shapes.with_prototype(cur_shape, proto);
    rt.heap.objects.get_mut(target.0).shape = next_shape;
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
            return Ok(JsValue::from_bool(x.is_sign_positive() == y.is_sign_positive()));
        }
        return Ok(JsValue::from_bool(x == y));
    }
    Ok(JsValue::from_bool(rt.strict_eq(a, b)))
}

fn object_has_own(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let key_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let key: PropKey = rt.value_to_prop_key(key_val);
    if let Some(obj) = target.as_object() {
        let shape = rt.heap.objects.get(obj.0).shape;
        return Ok(JsValue::from_bool(
            rt.heap.shapes.lookup_entry(shape, key).is_some(),
        ));
    }
    Ok(JsValue::FALSE)
}
