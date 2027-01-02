use std::collections::HashSet;

use js_common::AtomId;

use crate::arena::{ObjectId, RealmId};
use crate::builtins::define_method;
use crate::embedder::{HostPropertyDescriptor, VmError};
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

fn root_prop_key(rt: &mut Runtime, key: PropKey) {
    if let PropKey::Symbol(sym) = key {
        rt.push_root(JsValue::from_symbol(sym));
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

fn is_object_like(val: JsValue) -> bool {
    val.is_object() || val.is_array() || val.is_function() || val.is_host_object()
}

fn same_value(rt: &Runtime, a: JsValue, b: JsValue) -> bool {
    if a.is_number() && b.is_number() {
        let x = a.as_number().unwrap();
        let y = b.as_number().unwrap();
        if x.is_nan() && y.is_nan() {
            return true;
        }
        if x == 0.0 && y == 0.0 {
            return x.is_sign_positive() == y.is_sign_positive();
        }
        return x == y;
    }
    rt.strict_eq(a, b)
}

#[derive(Clone, Debug)]
pub(crate) struct PropDescriptor {
    pub(crate) has_value: bool,
    pub(crate) value: JsValue,
    pub(crate) has_writable: bool,
    pub(crate) writable: bool,
    pub(crate) has_get: bool,
    pub(crate) get: JsValue,
    pub(crate) has_set: bool,
    pub(crate) set: JsValue,
    pub(crate) has_enumerable: bool,
    pub(crate) enumerable: bool,
    pub(crate) has_configurable: bool,
    pub(crate) configurable: bool,
}

impl PropDescriptor {
    fn empty() -> Self {
        Self {
            has_value: false,
            value: JsValue::UNDEFINED,
            has_writable: false,
            writable: false,
            has_get: false,
            get: JsValue::UNDEFINED,
            has_set: false,
            set: JsValue::UNDEFINED,
            has_enumerable: false,
            enumerable: false,
            has_configurable: false,
            configurable: false,
        }
    }

    fn is_accessor(&self) -> bool {
        self.has_get || self.has_set
    }

    fn is_data(&self) -> bool {
        self.has_value || self.has_writable
    }
}

pub(crate) fn complete_descriptor(desc: &PropDescriptor) -> PropDescriptor {
    let mut out = PropDescriptor::empty();
    out.has_enumerable = true;
    out.enumerable = desc.has_enumerable && desc.enumerable;
    out.has_configurable = true;
    out.configurable = desc.has_configurable && desc.configurable;
    if desc.is_accessor() {
        out.has_get = true;
        out.get = if desc.has_get {
            desc.get
        } else {
            JsValue::UNDEFINED
        };
        out.has_set = true;
        out.set = if desc.has_set {
            desc.set
        } else {
            JsValue::UNDEFINED
        };
    } else {
        out.has_value = true;
        out.value = if desc.has_value {
            desc.value
        } else {
            JsValue::UNDEFINED
        };
        out.has_writable = true;
        out.writable = desc.has_writable && desc.writable;
    }
    out
}

fn descriptor_from_flags(
    value: JsValue,
    flags: PropertyFlags,
    accessor_get_set: Option<(JsValue, JsValue)>,
) -> PropDescriptor {
    let mut d = PropDescriptor::empty();
    d.has_enumerable = true;
    d.enumerable = flags.is_enumerable();
    d.has_configurable = true;
    d.configurable = flags.is_configurable();
    if let Some((get, set)) = accessor_get_set {
        d.has_get = true;
        d.get = get;
        d.has_set = true;
        d.set = set;
    } else {
        d.has_value = true;
        d.value = value;
        d.has_writable = true;
        d.writable = flags.is_writable();
    }
    d
}

fn has_prop_on_obj(
    rt: &mut Runtime,
    realm: RealmId,
    obj: ObjectId,
    key: PropKey,
) -> Result<bool, VmError> {
    if get_proxy(rt, obj).is_some() {
        proxy_has(rt, realm, obj, key)
    } else {
        Ok(rt.heap.has_property(obj, key))
    }
}

pub(crate) fn parse_property_descriptor(
    rt: &mut Runtime,
    realm: RealmId,
    desc_val: JsValue,
) -> Result<PropDescriptor, VmError> {
    let obj = if let Some(o) = desc_val.as_object() {
        o
    } else if let Some(o) = rt.ensure_define_target(realm, desc_val) {
        o
    } else if let Some(a) = desc_val.as_array() {
        rt.heap.ensure_array_backing_object(a)
    } else {
        return Err(VmError::TypeError(
            "property description must be an object".into(),
        ));
    };
    let root_mark = rt.roots.len();
    rt.push_root(desc_val);
    let set_atom = rt.intern("set");
    let res = (|| -> Result<PropDescriptor, VmError> {
        let mut d = PropDescriptor::empty();
        if has_prop_on_obj(rt, realm, obj, AtomId::ENUMERABLE.into())? {
            let v = rt.get_object_prop_with_getter(realm, obj, AtomId::ENUMERABLE.into())?;
            d.has_enumerable = true;
            d.enumerable = rt.is_truthy(v);
        }
        if has_prop_on_obj(rt, realm, obj, AtomId::CONFIGURABLE.into())? {
            let v = rt.get_object_prop_with_getter(realm, obj, AtomId::CONFIGURABLE.into())?;
            d.has_configurable = true;
            d.configurable = rt.is_truthy(v);
        }
        if has_prop_on_obj(rt, realm, obj, AtomId::VALUE.into())? {
            let v = rt.get_object_prop_with_getter(realm, obj, AtomId::VALUE.into())?;
            rt.push_root(v);
            d.has_value = true;
            d.value = v;
        }
        if has_prop_on_obj(rt, realm, obj, AtomId::WRITABLE.into())? {
            let v = rt.get_object_prop_with_getter(realm, obj, AtomId::WRITABLE.into())?;
            d.has_writable = true;
            d.writable = rt.is_truthy(v);
        }
        if has_prop_on_obj(rt, realm, obj, AtomId::GET.into())? {
            let v = rt.get_object_prop_with_getter(realm, obj, AtomId::GET.into())?;
            if !v.is_undefined() && !rt.is_callable_value(v) {
                return Err(VmError::TypeError(
                    "property descriptor getter must be callable".into(),
                ));
            }
            rt.push_root(v);
            d.has_get = true;
            d.get = v;
        }
        if has_prop_on_obj(rt, realm, obj, set_atom.into())? {
            let v = rt.get_object_prop_with_getter(realm, obj, set_atom.into())?;
            if !v.is_undefined() && !rt.is_callable_value(v) {
                return Err(VmError::TypeError(
                    "property descriptor setter must be callable".into(),
                ));
            }
            rt.push_root(v);
            d.has_set = true;
            d.set = v;
        }
        if (d.has_get || d.has_set) && (d.has_value || d.has_writable) {
            return Err(VmError::TypeError(
                "property descriptor cannot be both data and accessor".into(),
            ));
        }
        Ok(d)
    })();
    rt.pop_roots(root_mark);
    res
}

pub(crate) fn descriptor_to_js(rt: &mut Runtime, realm: RealmId, desc: &PropDescriptor) -> JsValue {
    let root_mark = rt.roots.len();
    rt.push_root(desc.value);
    rt.push_root(desc.get);
    rt.push_root(desc.set);
    let proto = rt.realms[realm.0 as usize].object_proto;
    let obj = rt.heap.alloc_object(Some(proto));
    let obj_val = JsValue::from_object(obj);
    rt.push_root(obj_val);
    if desc.has_value {
        rt.heap.set_own_property(obj, AtomId::VALUE, desc.value);
    }
    if desc.has_writable {
        rt.heap
            .set_own_property(obj, AtomId::WRITABLE, JsValue::from_bool(desc.writable));
    }
    if desc.has_get {
        rt.heap.set_own_property(obj, AtomId::GET, desc.get);
    }
    if desc.has_set {
        let set_atom = rt.intern("set");
        rt.heap.set_own_property(obj, set_atom, desc.set);
    }
    if desc.has_enumerable {
        rt.heap
            .set_own_property(obj, AtomId::ENUMERABLE, JsValue::from_bool(desc.enumerable));
    }
    if desc.has_configurable {
        rt.heap.set_own_property(
            obj,
            AtomId::CONFIGURABLE,
            JsValue::from_bool(desc.configurable),
        );
    }
    rt.pop_roots(root_mark);
    obj_val
}

pub(crate) fn host_descriptor_from_prop_descriptor(
    desc: &PropDescriptor,
) -> HostPropertyDescriptor {
    let mut out = HostPropertyDescriptor::default();
    if desc.has_value {
        out.value = Some(desc.value);
    }
    if desc.has_writable {
        out.writable = Some(desc.writable);
    }
    if desc.has_get {
        out.get = Some(desc.get);
    }
    if desc.has_set {
        out.set = Some(desc.set);
    }
    if desc.has_enumerable {
        out.enumerable = Some(desc.enumerable);
    }
    if desc.has_configurable {
        out.configurable = Some(desc.configurable);
    }
    out
}

pub(crate) fn host_descriptor_to_prop_descriptor(
    rt: &mut Runtime,
    realm: RealmId,
    host_id: crate::arena::HostObjectId,
    key: PropKey,
    desc: &HostPropertyDescriptor,
) -> Result<PropDescriptor, VmError> {
    let mut d = PropDescriptor::empty();
    d.has_enumerable = true;
    d.enumerable = desc.enumerable.unwrap_or(false);
    d.has_configurable = true;
    d.configurable = desc.configurable.unwrap_or(false);
    if desc.is_accessor() {
        d.has_get = true;
        d.get = desc.get.unwrap_or(JsValue::UNDEFINED);
        d.has_set = true;
        d.set = desc.set.unwrap_or(JsValue::UNDEFINED);
    } else {
        d.has_value = true;
        d.value = match desc.value {
            Some(value) => value,
            None => rt
                .host_get_prop_key_raw(realm, host_id, key)?
                .unwrap_or(JsValue::UNDEFINED),
        };
        d.has_writable = true;
        d.writable = desc.writable.unwrap_or(false);
    }
    Ok(d)
}

fn is_compatible_descriptor(
    rt: &Runtime,
    extensible: bool,
    desc: &PropDescriptor,
    current: Option<&PropDescriptor>,
) -> bool {
    let Some(current) = current else {
        return extensible;
    };
    if current.configurable {
        return true;
    }
    if desc.has_configurable && desc.configurable {
        return false;
    }
    if desc.has_enumerable && desc.enumerable != current.enumerable {
        return false;
    }
    let desc_accessor = desc.is_accessor();
    let desc_data = desc.is_data();
    let current_accessor = current.is_accessor();
    if desc_accessor && !current_accessor {
        return false;
    }
    if desc_data && current_accessor {
        return false;
    }
    if current_accessor {
        if desc.has_get && !same_value(rt, desc.get, current.get) {
            return false;
        }
        if desc.has_set && !same_value(rt, desc.set, current.set) {
            return false;
        }
    } else if !current.writable {
        if desc.has_writable && desc.writable {
            return false;
        }
        if desc.has_value && !same_value(rt, desc.value, current.value) {
            return false;
        }
    }
    true
}

fn object_own_desc(rt: &Runtime, obj_id: ObjectId, key: PropKey) -> Option<PropDescriptor> {
    let rec = *rt.heap.objects.get(obj_id.0);
    let entry = rt.heap.shapes.lookup_entry(rec.shape, key)?;
    let stored = rt.heap.prop_slots.get(rec.slots.0).values[entry.offset as usize];
    if entry.flags.is_accessor() {
        let (get, set) = stored
            .as_accessor()
            .map(|id| {
                let pair = rt.heap.accessors.get(id.0);
                (pair.getter, pair.setter)
            })
            .unwrap_or((JsValue::UNDEFINED, JsValue::UNDEFINED));
        Some(descriptor_from_flags(
            JsValue::UNDEFINED,
            entry.flags,
            Some((get, set)),
        ))
    } else {
        Some(descriptor_from_flags(stored, entry.flags, None))
    }
}

fn data_desc(
    value: JsValue,
    writable: bool,
    enumerable: bool,
    configurable: bool,
) -> PropDescriptor {
    let mut d = PropDescriptor::empty();
    d.has_value = true;
    d.value = value;
    d.has_writable = true;
    d.writable = writable;
    d.has_enumerable = true;
    d.enumerable = enumerable;
    d.has_configurable = true;
    d.configurable = configurable;
    d
}

fn string_own_desc(rt: &mut Runtime, string_val: JsValue, key: PropKey) -> Option<PropDescriptor> {
    let value = rt.string_own_value(string_val, key)?;
    let is_length = key == PropKey::Atom(AtomId::LENGTH);
    Some(data_desc(value, false, !is_length, false))
}

fn array_own_desc(
    rt: &Runtime,
    arr_id: crate::arena::ArrayId,
    key: PropKey,
) -> Option<PropDescriptor> {
    let arr = rt.heap.arrays.get(arr_id.0);
    let frozen = arr.frozen;
    if key == PropKey::Atom(AtomId::LENGTH) {
        return Some(data_desc(
            JsValue::from_int32(arr.elements.len() as i32),
            !frozen,
            false,
            false,
        ));
    }
    if let PropKey::Atom(atom) = key {
        if let Some(idx) = crate::heap::parse_canonical_index(rt.atoms.get(atom)) {
            if idx < arr.elements.len() && !arr.is_hole(idx) {
                return Some(data_desc(arr.elements[idx], !frozen, true, !frozen));
            }
        }
    }
    if let Some(props) = arr.props {
        return object_own_desc(rt, props, key);
    }
    None
}

pub(crate) fn target_own_desc(
    rt: &mut Runtime,
    realm: RealmId,
    target: JsValue,
    key: PropKey,
) -> Result<Option<PropDescriptor>, VmError> {
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            let desc_val = proxy_get_own_property_descriptor(rt, realm, obj_id, key)?;
            if desc_val.is_undefined() {
                return Ok(None);
            }
            let desc = parse_property_descriptor(rt, realm, desc_val)?;
            return Ok(Some(complete_descriptor(&desc)));
        }
        if let Some(string_val) = rt.string_wrapper_value(obj_id) {
            if let PropKey::Atom(atom) = key {
                if rt.atoms.get(atom).starts_with('\0') {
                    return Ok(None);
                }
            }
            if let Some(desc) = string_own_desc(rt, string_val, key) {
                return Ok(Some(desc));
            }
        }
        return Ok(object_own_desc(rt, obj_id, key));
    }
    if let Some(arr_id) = target.as_array() {
        return Ok(array_own_desc(rt, arr_id, key));
    }
    if target.is_string() {
        return Ok(string_own_desc(rt, target, key));
    }
    if let Some(fid) = target.as_function() {
        if key == PropKey::Atom(AtomId::PROTOTYPE) && rt.function_has_own_prototype(fid) {
            let proto_obj = rt.ensure_function_prototype(realm, fid);
            let writable = rt.heap.functions.get(fid.0).prototype_writable;
            return Ok(Some(data_desc(
                JsValue::from_object(proto_obj),
                writable,
                false,
                false,
            )));
        }
        if let Some(backing) = rt.heap.functions.get(fid.0).backing_object {
            if let Some(desc) = object_own_desc(rt, backing, key) {
                return Ok(Some(desc));
            }
        }
        if key == PropKey::Atom(AtomId::NAME) {
            let func = rt.heap.functions.get(fid.0);
            if func.name_deleted {
                return Ok(None);
            }
            let name_atom = func
                .name_override
                .or(rt.heap.protos[func.proto_id as usize].name);
            let name = name_atom
                .map(|a| rt.atoms.get(a).to_string())
                .unwrap_or_default();
            let value = rt.alloc_string_value(&name);
            return Ok(Some(data_desc(value, false, false, true)));
        }
        if key == PropKey::Atom(AtomId::LENGTH) {
            let func = rt.heap.functions.get(fid.0);
            if func.length_deleted {
                return Ok(None);
            }
            let count = rt.heap.protos[func.proto_id as usize].function_length as i32;
            return Ok(Some(data_desc(
                JsValue::from_int32(count),
                false,
                false,
                true,
            )));
        }
        return Ok(None);
    }
    if let Some(nid) = target.as_native_fn() {
        let Some(entry) = rt.heap.native_fn(nid) else {
            return Ok(None);
        };
        if let Some(backing) = entry.backing_object {
            if let Some(desc) = object_own_desc(rt, backing, key) {
                return Ok(Some(desc));
            }
        }
        if key == PropKey::Atom(AtomId::NAME) {
            if entry.name_deleted {
                return Ok(None);
            }
            let name = rt.atoms.get(entry.name).to_string();
            let value = rt.alloc_string_value(&name);
            return Ok(Some(data_desc(value, false, false, true)));
        }
        if key == PropKey::Atom(AtomId::LENGTH) {
            if entry.length_deleted {
                return Ok(None);
            }
            return Ok(Some(data_desc(
                JsValue::from_int32(entry.length as i32),
                false,
                false,
                true,
            )));
        }
        return Ok(None);
    }
    if let Some(host_id) = target.as_host_object() {
        if let Some(desc) = rt.host_own_property_descriptor(realm, host_id, key)? {
            return Ok(Some(host_descriptor_to_prop_descriptor(
                rt, realm, host_id, key, &desc,
            )?));
        }
        return Ok(None);
    }
    Ok(None)
}

fn target_is_extensible(
    rt: &mut Runtime,
    realm: RealmId,
    target: JsValue,
) -> Result<bool, VmError> {
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            return proxy_is_extensible(rt, realm, obj_id);
        }
        return Ok(rt.heap.is_extensible(obj_id));
    }
    if let Some(arr_id) = target.as_array() {
        return Ok(!rt.heap.arrays.get(arr_id.0).frozen);
    }
    if let Some(fid) = target.as_function() {
        if let Some(backing) = rt.heap.functions.get(fid.0).backing_object {
            return Ok(rt.heap.is_extensible(backing));
        }
        return Ok(true);
    }
    if let Some(nid) = target.as_native_fn() {
        if let Some(backing) = rt.heap.native_fn(nid).and_then(|e| e.backing_object) {
            return Ok(rt.heap.is_extensible(backing));
        }
        return Ok(true);
    }
    if let Some(host_id) = target.as_host_object() {
        return Ok(rt.host_is_extensible(host_id));
    }
    Ok(false)
}

fn target_prevent_extensions(
    rt: &mut Runtime,
    realm: RealmId,
    target: JsValue,
) -> Result<bool, VmError> {
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            return proxy_prevent_extensions(rt, realm, obj_id);
        }
        rt.heap.prevent_extensions(obj_id);
        return Ok(true);
    }
    if let Some(arr_id) = target.as_array() {
        rt.heap.arrays.get_mut(arr_id.0).frozen = true;
        if let Some(props) = rt.heap.arrays.get(arr_id.0).props {
            rt.heap.prevent_extensions(props);
        }
        return Ok(true);
    }
    if let Some(fid) = target.as_function() {
        let obj_proto = rt.realms[realm.0 as usize].object_proto;
        let backing = rt.heap.ensure_fn_backing_object(fid, obj_proto);
        rt.heap.prevent_extensions(backing);
        return Ok(true);
    }
    if let Some(nid) = target.as_native_fn() {
        let obj_proto = rt.realms[realm.0 as usize].object_proto;
        if rt.heap.native_fn(nid).is_some() {
            let backing = rt.heap.ensure_native_backing_object(nid, obj_proto);
            rt.heap.prevent_extensions(backing);
        }
        return Ok(true);
    }
    if let Some(host_id) = target.as_host_object() {
        return Ok(rt.host_prevent_extensions(host_id));
    }
    Ok(false)
}

fn function_prototype_value(rt: &Runtime, realm: RealmId, backing: Option<ObjectId>) -> JsValue {
    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    let fn_proto = rt.realms[realm.0 as usize].function_proto;
    if let Some(b) = backing {
        let shape = rt.heap.objects.get(b.0).shape;
        if let Some(proto_obj) = rt.heap.shapes.get(shape).prototype {
            if let Some(fn_val) = rt.find_fn_by_backing(proto_obj) {
                return fn_val;
            }
            if proto_obj != obj_proto {
                return JsValue::from_object(proto_obj);
            }
        }
    }
    JsValue::from_object(fn_proto)
}

pub(crate) fn target_get_prototype(
    rt: &mut Runtime,
    realm: RealmId,
    target: JsValue,
) -> Result<JsValue, VmError> {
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
    if let Some(arr_id) = target.as_array() {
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
    if let Some(fid) = target.as_function() {
        let backing = rt.heap.functions.get(fid.0).backing_object;
        return Ok(function_prototype_value(rt, realm, backing));
    }
    if let Some(nid) = target.as_native_fn() {
        let backing = rt.heap.native_fn(nid).and_then(|e| e.backing_object);
        return Ok(function_prototype_value(rt, realm, backing));
    }
    if let Some(host_id) = target.as_host_object() {
        return Ok(rt
            .host_prototype(realm, host_id)
            .map(JsValue::from_object)
            .unwrap_or(JsValue::NULL));
    }
    Ok(JsValue::NULL)
}

fn resolve_prototype_object(
    rt: &mut Runtime,
    realm: RealmId,
    proto_val: JsValue,
) -> Result<Option<ObjectId>, VmError> {
    if proto_val.is_null() {
        return Ok(None);
    }
    if let Some(id) = proto_val.as_object() {
        return Ok(Some(id));
    }
    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    if let Some(arr_id) = proto_val.as_array() {
        return Ok(Some(rt.heap.ensure_array_backing_object(arr_id)));
    }
    if let Some(fid) = proto_val.as_function() {
        return Ok(Some(rt.heap.ensure_fn_backing_object(fid, obj_proto)));
    }
    if let Some(nid) = proto_val.as_native_fn() {
        if rt.heap.native_fn(nid).is_some() {
            return Ok(Some(rt.heap.ensure_native_backing_object(nid, obj_proto)));
        }
    }
    Err(VmError::TypeError(
        "prototype must be an object or null".into(),
    ))
}

fn value_set_prototype(
    rt: &mut Runtime,
    realm: RealmId,
    target: JsValue,
    proto_val: JsValue,
) -> Result<bool, VmError> {
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            return proxy_set_proto(rt, realm, obj_id, proto_val);
        }
    }
    let new_proto = resolve_prototype_object(rt, realm, proto_val)?;
    if let Some(obj_id) = target.as_object() {
        let shape = rt.heap.objects.get(obj_id.0).shape;
        let current = rt.heap.shapes.get(shape).prototype;
        if !rt.heap.is_extensible(obj_id) && current != new_proto {
            return Ok(false);
        }
        rt.heap.set_object_prototype(obj_id, new_proto);
        return Ok(true);
    }
    if let Some(arr_id) = target.as_array() {
        let frozen = rt.heap.arrays.get(arr_id.0).frozen;
        let current = rt
            .heap
            .arrays
            .get(arr_id.0)
            .props
            .map(|p| {
                let shape = rt.heap.objects.get(p.0).shape;
                rt.heap.shapes.get(shape).prototype
            })
            .unwrap_or(None);
        if frozen && current != new_proto {
            return Ok(false);
        }
        let backing = rt.heap.ensure_array_backing_object(arr_id);
        rt.heap.set_object_prototype(backing, new_proto);
        return Ok(true);
    }
    if let Some(fid) = target.as_function() {
        let obj_proto = rt.realms[realm.0 as usize].object_proto;
        let backing = rt.heap.ensure_fn_backing_object(fid, obj_proto);
        let shape = rt.heap.objects.get(backing.0).shape;
        let current = rt.heap.shapes.get(shape).prototype;
        if !rt.heap.is_extensible(backing) && current != new_proto {
            return Ok(false);
        }
        rt.heap.set_object_prototype(backing, new_proto);
        return Ok(true);
    }
    if let Some(nid) = target.as_native_fn() {
        if rt.heap.native_fn(nid).is_none() {
            return Ok(false);
        }
        let obj_proto = rt.realms[realm.0 as usize].object_proto;
        let backing = rt.heap.ensure_native_backing_object(nid, obj_proto);
        let shape = rt.heap.objects.get(backing.0).shape;
        let current = rt.heap.shapes.get(shape).prototype;
        if !rt.heap.is_extensible(backing) && current != new_proto {
            return Ok(false);
        }
        rt.heap.set_object_prototype(backing, new_proto);
        return Ok(true);
    }
    Ok(false)
}

pub fn proxy_get(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
    key: PropKey,
    receiver: JsValue,
) -> Result<JsValue, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.roots.len();
    root_prop_key(rt, key);
    rt.push_root(target);
    rt.push_root(handler);
    rt.push_root(receiver);
    let res = (|| -> Result<JsValue, VmError> {
        let trap = get_trap(rt, realm, handler, "get")?;
        let result = if let Some(trap) = trap {
            let key_val = prop_key_to_value(rt, key);
            rt.push_root(key_val);
            rt.call_value(realm, trap, handler, &[target, key_val, receiver])?
        } else {
            forward_get(rt, realm, target, key, receiver)?
        };
        rt.push_root(result);
        if let Some(target_desc) = target_own_desc(rt, realm, target, key)? {
            if !target_desc.configurable {
                if target_desc.is_accessor() {
                    if target_desc.get.is_undefined() && !result.is_undefined() {
                        return Err(VmError::TypeError(
                            "Proxy get trap must return undefined for a non-configurable accessor without getter".into(),
                        ));
                    }
                } else if !target_desc.writable && !same_value(rt, result, target_desc.value) {
                    return Err(VmError::TypeError(
                        "Proxy get trap returned an incompatible value for a non-configurable read-only property".into(),
                    ));
                }
            }
        }
        Ok(result)
    })();
    rt.pop_roots(root);
    res
}

fn lookup_set_target(
    rt: &Runtime,
    realm: RealmId,
    target: JsValue,
    key: PropKey,
) -> (bool, bool, JsValue) {
    // Returns (found, writable_or_has_setter, setter)
    if let Some(obj_id) = target.as_object() {
        if let Some((stored, flags)) = rt.heap.lookup_property_entry(obj_id, key) {
            if flags.is_accessor() {
                let setter = stored
                    .as_accessor()
                    .map(|id| rt.heap.accessors.get(id.0).setter)
                    .unwrap_or(JsValue::UNDEFINED);
                return (true, setter.is_function(), setter);
            }
            return (true, flags.is_writable(), JsValue::UNDEFINED);
        }
        return (false, false, JsValue::UNDEFINED);
    }
    if let Some(arr_id) = target.as_array() {
        let frozen = rt.heap.arrays.get(arr_id.0).frozen;
        if key == PropKey::Atom(AtomId::LENGTH) {
            return (true, !frozen, JsValue::UNDEFINED);
        }
        if let PropKey::Atom(atom) = key {
            if let Some(idx) = crate::heap::parse_canonical_index(rt.atoms.get(atom)) {
                let arr = rt.heap.arrays.get(arr_id.0);
                if idx < arr.elements.len() && !arr.is_hole(idx) {
                    return (true, !frozen, JsValue::UNDEFINED);
                }
            }
        }
        if let Some(props) = rt.heap.arrays.get(arr_id.0).props {
            if let Some((stored, flags)) = rt.heap.lookup_property_entry(props, key) {
                if flags.is_accessor() {
                    let setter = stored
                        .as_accessor()
                        .map(|id| rt.heap.accessors.get(id.0).setter)
                        .unwrap_or(JsValue::UNDEFINED);
                    return (true, setter.is_function(), setter);
                }
                return (true, flags.is_writable(), JsValue::UNDEFINED);
            }
        }
        let proto = rt.realms[realm.0 as usize].array_proto;
        if let Some((stored, flags)) = rt.heap.lookup_property_entry(proto, key) {
            if flags.is_accessor() {
                let setter = stored
                    .as_accessor()
                    .map(|id| rt.heap.accessors.get(id.0).setter)
                    .unwrap_or(JsValue::UNDEFINED);
                return (true, setter.is_function(), setter);
            }
            return (true, flags.is_writable(), JsValue::UNDEFINED);
        }
        return (false, false, JsValue::UNDEFINED);
    }
    if target.is_function() {
        let backing = if let Some(fid) = target.as_function() {
            rt.heap.functions.get(fid.0).backing_object
        } else if let Some(nid) = target.as_native_fn() {
            rt.heap.native_fn(nid).and_then(|e| e.backing_object)
        } else {
            None
        };
        if let Some(b) = backing {
            if let Some((stored, flags)) = rt.heap.lookup_property_entry(b, key) {
                if flags.is_accessor() {
                    let setter = stored
                        .as_accessor()
                        .map(|id| rt.heap.accessors.get(id.0).setter)
                        .unwrap_or(JsValue::UNDEFINED);
                    return (true, setter.is_function(), setter);
                }
                return (true, flags.is_writable(), JsValue::UNDEFINED);
            }
        }
        let (name_deleted, length_deleted) = if let Some(fid) = target.as_function() {
            let f = rt.heap.functions.get(fid.0);
            (f.name_deleted, f.length_deleted)
        } else if let Some(nid) = target.as_native_fn() {
            rt.heap
                .native_fn(nid)
                .map(|e| (e.name_deleted, e.length_deleted))
                .unwrap_or((true, true))
        } else {
            (true, true)
        };
        if key == PropKey::Atom(AtomId::NAME) && !name_deleted {
            return (true, false, JsValue::UNDEFINED);
        }
        if key == PropKey::Atom(AtomId::LENGTH) && !length_deleted {
            return (true, false, JsValue::UNDEFINED);
        }
        let proto = rt.realms[realm.0 as usize].function_proto;
        if let Some((stored, flags)) = rt.heap.lookup_property_entry(proto, key) {
            if flags.is_accessor() {
                let setter = stored
                    .as_accessor()
                    .map(|id| rt.heap.accessors.get(id.0).setter)
                    .unwrap_or(JsValue::UNDEFINED);
                return (true, setter.is_function(), setter);
            }
            return (true, flags.is_writable(), JsValue::UNDEFINED);
        }
        return (false, false, JsValue::UNDEFINED);
    }
    (false, false, JsValue::UNDEFINED)
}

fn desc_value_only(value: JsValue) -> PropDescriptor {
    let mut d = PropDescriptor::empty();
    d.has_value = true;
    d.value = value;
    d
}

fn desc_default_data(value: JsValue) -> PropDescriptor {
    let mut d = PropDescriptor::empty();
    d.has_value = true;
    d.value = value;
    d.has_writable = true;
    d.writable = true;
    d.has_enumerable = true;
    d.enumerable = true;
    d.has_configurable = true;
    d.configurable = true;
    d
}

fn receiver_set_value(
    rt: &mut Runtime,
    realm: RealmId,
    receiver: JsValue,
    key: PropKey,
    val: JsValue,
) -> Result<bool, VmError> {
    if let Some(obj_id) = receiver.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            let existing = target_own_desc(rt, realm, receiver, key)?;
            let desc = if let Some(cur) = existing {
                if cur.is_accessor() || !cur.writable {
                    return Ok(false);
                }
                desc_value_only(val)
            } else {
                desc_default_data(val)
            };
            return proxy_define_property(rt, realm, obj_id, key, &desc);
        }
        if rt.is_module_namespace(realm, obj_id) {
            return Ok(false);
        }
        if let Some(s) = rt.string_wrapper_value(obj_id) {
            if rt.string_own_key_exists(s, key) {
                return Ok(false);
            }
        }
        if let Some((_, flags)) = rt.heap.lookup_own_property_entry(obj_id, key) {
            if flags.is_accessor() || !flags.is_writable() {
                return Ok(false);
            }
            return Ok(rt.heap.set_own_property_key(obj_id, key, val));
        }
        if !rt.heap.is_extensible(obj_id) {
            return Ok(false);
        }
        rt.heap
            .set_own_property_with_flags(obj_id, key, val, PropertyFlags::DEFAULT_DATA);
        return Ok(true);
    }
    if let Some(arr_id) = receiver.as_array() {
        if rt.heap.arrays.get(arr_id.0).frozen {
            return Ok(false);
        }
        if key == PropKey::Atom(AtomId::LENGTH) {
            let n = val.to_number_lossy();
            if !n.is_finite() || n < 0.0 || n.fract() != 0.0 || n > u32::MAX as f64 {
                return Ok(false);
            }
            rt.heap.arrays.get_mut(arr_id.0).set_len(n as usize);
            return Ok(true);
        }
        if let PropKey::Atom(atom) = key {
            if let Some(idx) = crate::heap::parse_canonical_index(rt.atoms.get(atom)) {
                rt.heap.write_barrier(val);
                rt.heap.arrays.get_mut(arr_id.0).set_index(idx, val);
                return Ok(true);
            }
        }
        let props = rt.heap.ensure_array_backing_object(arr_id);
        return receiver_set_value(rt, realm, JsValue::from_object(props), key, val);
    }
    if let Some(nid) = receiver.as_native_fn() {
        if let Some(existing) = target_own_desc(rt, realm, receiver, key)? {
            if existing.is_accessor() || !existing.writable {
                return Ok(false);
            }
        }
        rt.set_native_function_property(realm, nid, key, val, false)?;
        return Ok(true);
    }
    if receiver.is_function() {
        let Some(props) = rt.ensure_define_target(realm, receiver) else {
            return Ok(false);
        };
        return receiver_set_value(rt, realm, JsValue::from_object(props), key, val);
    }
    Ok(false)
}

fn forward_set(
    rt: &mut Runtime,
    realm: RealmId,
    target: JsValue,
    key: PropKey,
    val: JsValue,
    receiver: JsValue,
) -> Result<bool, VmError> {
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            return proxy_set(rt, realm, obj_id, key, val, receiver);
        }
        if rt.is_module_namespace(realm, obj_id) {
            return Ok(false);
        }
    }
    if let Some(host_id) = target.as_host_object() {
        if receiver == target {
            return rt.host_set_prop_status(realm, host_id, key, val);
        }
        if receiver_set_value(rt, realm, receiver, key, val)? {
            return Ok(true);
        }
        return rt.host_set_prop_status(realm, host_id, key, val);
    }
    let (found, writable, setter) = lookup_set_target(rt, realm, target, key);
    if found {
        if !setter.is_undefined() {
            if setter.is_function() {
                rt.call_value(realm, setter, receiver, &[val])?;
                return Ok(true);
            }
            return Ok(false);
        }
        if !writable {
            return Ok(false);
        }
    }
    receiver_set_value(rt, realm, receiver, key, val)
}

fn forward_get(
    rt: &mut Runtime,
    realm: RealmId,
    target: JsValue,
    key: PropKey,
    receiver: JsValue,
) -> Result<JsValue, VmError> {
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            return proxy_get(rt, realm, obj_id, key, receiver);
        }
        return rt.get_object_prop_with_receiver(realm, obj_id, receiver, key);
    }
    if let Some(arr_id) = target.as_array() {
        if key == PropKey::Atom(AtomId::LENGTH) {
            return Ok(JsValue::from_int32(
                rt.heap.arrays.get(arr_id.0).elements.len() as i32,
            ));
        }
        if let PropKey::Atom(atom) = key {
            if let Some(idx) = crate::heap::parse_canonical_index(rt.atoms.get(atom)) {
                let arr = rt.heap.arrays.get(arr_id.0);
                if idx < arr.elements.len() && !arr.is_hole(idx) {
                    return Ok(arr.elements[idx]);
                }
            }
        }
        if let Some(props) = rt.heap.arrays.get(arr_id.0).props {
            if rt.heap.has_property(props, key) {
                return rt.get_object_prop_with_receiver(realm, props, receiver, key);
            }
        }
        let ap = rt.realms[realm.0 as usize].array_proto;
        return rt.get_object_prop_with_receiver(realm, ap, receiver, key);
    }
    if let Some(fid) = target.as_function() {
        if key == PropKey::Atom(AtomId::PROTOTYPE) && rt.function_has_own_prototype(fid) {
            let proto = rt.ensure_function_prototype(realm, fid);
            return Ok(JsValue::from_object(proto));
        }
        if let Some(backing) = rt.heap.functions.get(fid.0).backing_object {
            if rt.heap.has_property(backing, key) {
                return rt.get_object_prop_with_receiver(realm, backing, receiver, key);
            }
        }
        if key == PropKey::Atom(AtomId::NAME) {
            let func = rt.heap.functions.get(fid.0);
            if func.name_deleted {
                return Ok(JsValue::UNDEFINED);
            }
            let name_atom = func
                .name_override
                .or(rt.heap.protos[func.proto_id as usize].name);
            let name = name_atom
                .map(|a| rt.atoms.get(a).to_string())
                .unwrap_or_default();
            return Ok(rt.alloc_string_value(&name));
        }
        if key == PropKey::Atom(AtomId::LENGTH) {
            let func = rt.heap.functions.get(fid.0);
            if func.length_deleted {
                return Ok(JsValue::UNDEFINED);
            }
            let count = rt.heap.protos[func.proto_id as usize].function_length as i32;
            return Ok(JsValue::from_int32(count));
        }
        let fn_proto = rt.realms[realm.0 as usize].function_proto;
        return rt.get_object_prop_with_receiver(realm, fn_proto, receiver, key);
    }
    if let Some(nid) = target.as_native_fn() {
        let Some(entry) = rt.heap.native_fn(nid) else {
            return Ok(JsValue::UNDEFINED);
        };
        if let Some(backing) = entry.backing_object {
            if rt.heap.has_property(backing, key) {
                return rt.get_object_prop_with_receiver(realm, backing, receiver, key);
            }
        }
        if key == PropKey::Atom(AtomId::NAME) && !entry.name_deleted {
            let name = rt.atoms.get(entry.name).to_string();
            return Ok(rt.alloc_string_value(&name));
        }
        if key == PropKey::Atom(AtomId::LENGTH) && !entry.length_deleted {
            return Ok(JsValue::from_int32(entry.length as i32));
        }
        let fn_proto = rt.realms[realm.0 as usize].function_proto;
        return rt.get_object_prop_with_receiver(realm, fn_proto, receiver, key);
    }
    if let Some(host_id) = target.as_host_object() {
        return rt.host_get_prop(realm, host_id, key);
    }
    Ok(JsValue::UNDEFINED)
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
    let root = rt.roots.len();
    root_prop_key(rt, key);
    rt.push_root(target);
    rt.push_root(handler);
    rt.push_root(value);
    rt.push_root(receiver);
    let res = (|| -> Result<bool, VmError> {
        let trap = get_trap(rt, realm, handler, "set")?;
        let ok = if let Some(trap) = trap {
            let key_val = prop_key_to_value(rt, key);
            rt.push_root(key_val);
            let out = rt.call_value(realm, trap, handler, &[target, key_val, value, receiver])?;
            rt.is_truthy(out)
        } else {
            return forward_set(rt, realm, target, key, value, receiver);
        };
        if !ok {
            return Ok(false);
        }
        if let Some(target_desc) = target_own_desc(rt, realm, target, key)? {
            if target_desc.is_accessor() {
                if target_desc.set.is_undefined() {
                    return Err(VmError::TypeError(
                        "Proxy set trap cannot report success for a non-configurable accessor without setter".into(),
                    ));
                }
            } else if !target_desc.writable {
                return Err(VmError::TypeError(
                    "Proxy set trap cannot report success for a non-configurable read-only property".into(),
                ));
            }
        } else if !target_is_extensible(rt, realm, target)? {
            return Err(VmError::TypeError(
                "Proxy set trap cannot report success for a non-extensible target".into(),
            ));
        }
        Ok(true)
    })();
    rt.pop_roots(root);
    res
}

fn has_target_property(
    rt: &mut Runtime,
    realm: RealmId,
    target: JsValue,
    key: PropKey,
) -> Result<bool, VmError> {
    rt.has_property_value(realm, target, key)
}

pub fn proxy_has(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
    key: PropKey,
) -> Result<bool, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.roots.len();
    root_prop_key(rt, key);
    rt.push_root(target);
    rt.push_root(handler);
    let res = (|| -> Result<bool, VmError> {
        let trap = get_trap(rt, realm, handler, "has")?;
        let Some(trap) = trap else {
            return has_target_property(rt, realm, target, key);
        };
        let key_val = prop_key_to_value(rt, key);
        rt.push_root(key_val);
        let out = rt.call_value(realm, trap, handler, &[target, key_val])?;
        let found = rt.is_truthy(out);
        if !found {
            if let Some(target_desc) = target_own_desc(rt, realm, target, key)? {
                if !target_desc.configurable {
                    return Err(VmError::TypeError(
                        "Proxy has trap cannot report false for a non-configurable property".into(),
                    ));
                }
                if !target_is_extensible(rt, realm, target)? {
                    return Err(VmError::TypeError(
                        "Proxy has trap cannot report false for a property of a non-extensible target".into(),
                    ));
                }
            }
        }
        Ok(found)
    })();
    rt.pop_roots(root);
    res
}

fn target_delete(
    rt: &mut Runtime,
    realm: RealmId,
    target: JsValue,
    key: PropKey,
) -> Result<bool, VmError> {
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            return proxy_delete(rt, realm, obj_id, key);
        }
        if let Some(s) = rt.string_wrapper_value(obj_id) {
            if rt.string_own_key_exists(s, key) {
                return Ok(false);
            }
        }
        return Ok(rt.heap.delete_own_property(obj_id, key));
    }
    if let Some(arr_id) = target.as_array() {
        if rt.heap.arrays.get(arr_id.0).frozen || key == PropKey::Atom(AtomId::LENGTH) {
            return Ok(false);
        }
        if let PropKey::Atom(atom) = key {
            if let Some(idx) = crate::heap::parse_canonical_index(rt.atoms.get(atom)) {
                let arr = rt.heap.arrays.get_mut(arr_id.0);
                if idx < arr.elements.len() {
                    if !arr.is_hole(idx) {
                        arr.mark_hole(idx);
                    }
                    return Ok(true);
                }
            }
        }
        if let Some(props) = rt.heap.arrays.get(arr_id.0).props {
            return Ok(rt.heap.delete_own_property(props, key));
        }
        return Ok(true);
    }
    if let Some(fid) = target.as_function() {
        if let Some(backing) = rt.heap.functions.get(fid.0).backing_object {
            return Ok(rt.heap.delete_own_property(backing, key));
        }
        return Ok(true);
    }
    if let Some(nid) = target.as_native_fn() {
        if rt.heap.native_fn(nid).is_none() {
            return Ok(false);
        }
        return Ok(rt.delete_native_function_property(nid, key));
    }
    if let Some(host_id) = target.as_host_object() {
        return rt.host_delete_property(realm, host_id, key);
    }
    Ok(true)
}

pub fn proxy_delete(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
    key: PropKey,
) -> Result<bool, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.roots.len();
    root_prop_key(rt, key);
    rt.push_root(target);
    rt.push_root(handler);
    let res = (|| -> Result<bool, VmError> {
        let trap = get_trap(rt, realm, handler, "deleteProperty")?;
        let Some(trap) = trap else {
            return target_delete(rt, realm, target, key);
        };
        let key_val = prop_key_to_value(rt, key);
        rt.push_root(key_val);
        let out = rt.call_value(realm, trap, handler, &[target, key_val])?;
        let ok = rt.is_truthy(out);
        if !ok {
            return Ok(false);
        }
        if let Some(target_desc) = target_own_desc(rt, realm, target, key)? {
            if !target_desc.configurable {
                return Err(VmError::TypeError(
                    "Proxy deleteProperty trap cannot report success for a non-configurable property".into(),
                ));
            }
            if !target_is_extensible(rt, realm, target)? {
                return Err(VmError::TypeError(
                    "Proxy deleteProperty trap cannot report success for a property of a non-extensible target".into(),
                ));
            }
        }
        Ok(true)
    })();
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
    let root = rt.roots.len();
    rt.push_root(target);
    rt.push_root(handler);
    rt.push_root(this_arg);
    for &a in args {
        rt.push_root(a);
    }
    let res = (|| -> Result<JsValue, VmError> {
        if !rt.is_callable_value(target) {
            return Err(VmError::TypeError("Proxy target is not callable".into()));
        }
        let trap = get_trap(rt, realm, handler, "apply")?;
        if let Some(trap) = trap {
            let args_arr = JsValue::from_array(rt.heap.alloc_array(args.to_vec()));
            rt.push_root(args_arr);
            rt.call_value(realm, trap, handler, &[target, this_arg, args_arr])
        } else {
            rt.call_value(realm, target, this_arg, args)
        }
    })();
    rt.pop_roots(root);
    res
}

fn is_constructor_value(rt: &Runtime, val: JsValue) -> bool {
    if let Some(fid) = val.as_function() {
        return rt.heap.functions.get(fid.0).is_constructor;
    }
    if let Some(nid) = val.as_native_fn() {
        return rt.heap.native_fn(nid).is_some_and(|e| e.is_constructor);
    }
    if let Some(host_id) = val.as_host_object() {
        return rt.host_is_constructor(host_id);
    }
    if let Some(obj_id) = val.as_object() {
        if let Some((target, _, _)) = get_proxy(rt, obj_id) {
            return is_constructor_value(rt, target);
        }
    }
    false
}

fn proxy_construct_with_new_target(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
    args: &[JsValue],
    new_target: JsValue,
) -> Result<JsValue, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.roots.len();
    rt.push_root(target);
    rt.push_root(handler);
    rt.push_root(new_target);
    for &a in args {
        rt.push_root(a);
    }
    let res = (|| -> Result<JsValue, VmError> {
        if !is_constructor_value(rt, target) {
            return Err(VmError::TypeError(
                "Proxy target is not a constructor".into(),
            ));
        }
        let trap = get_trap(rt, realm, handler, "construct")?;
        if let Some(trap) = trap {
            let args_arr = JsValue::from_array(rt.heap.alloc_array(args.to_vec()));
            rt.push_root(args_arr);
            let result = rt.call_value(realm, trap, handler, &[target, args_arr, new_target])?;
            rt.push_root(result);
            if !is_object_like(result) {
                return Err(VmError::TypeError(
                    "Proxy construct trap must return an object".into(),
                ));
            }
            Ok(result)
        } else {
            construct_value(rt, realm, target, args, new_target)
        }
    })();
    rt.pop_roots(root);
    res
}

pub fn proxy_construct(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let new_target = JsValue::from_object(proxy_id);
    proxy_construct_with_new_target(rt, realm, proxy_id, args, new_target)
}

fn extract_trap_keys(
    rt: &mut Runtime,
    realm: RealmId,
    trap_result: JsValue,
) -> Result<Vec<JsValue>, VmError> {
    if let Some(arr_id) = trap_result.as_array() {
        let elements = rt.heap.arrays.get(arr_id.0).elements.clone();
        for &k in &elements {
            rt.push_root(k);
        }
        return Ok(elements);
    }
    if let Some(obj_id) = trap_result.as_object() {
        let len_val = rt.get_object_prop_with_getter(realm, obj_id, AtomId::LENGTH.into())?;
        let n = len_val.to_number_lossy();
        if !n.is_finite() || n <= 0.0 {
            return Ok(Vec::new());
        }
        let len = n.min(1_000_000.0) as usize;
        let mut keys = Vec::with_capacity(len);
        for i in 0..len {
            let key_atom = rt.atoms.intern(&i.to_string());
            let v = rt.get_object_prop_with_getter(realm, obj_id, key_atom.into())?;
            rt.push_root(v);
            keys.push(v);
        }
        return Ok(keys);
    }
    Err(VmError::TypeError(
        "Proxy ownKeys trap must return an object".into(),
    ))
}

pub fn proxy_own_keys(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
) -> Result<Vec<JsValue>, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.roots.len();
    rt.push_root(target);
    rt.push_root(handler);
    let res = (|| -> Result<Vec<JsValue>, VmError> {
        let trap = get_trap(rt, realm, handler, "ownKeys")?;
        let Some(trap) = trap else {
            return own_property_keys(rt, realm, target);
        };
        let trap_res = rt.call_value(realm, trap, handler, &[target])?;
        rt.push_root(trap_res);
        let keys = extract_trap_keys(rt, realm, trap_res)?;
        let mut seen = HashSet::new();
        let mut key_props = Vec::with_capacity(keys.len());
        for &k in &keys {
            if !k.is_string() && !k.is_symbol() {
                return Err(VmError::TypeError(
                    "Proxy ownKeys trap must return only string and symbol keys".into(),
                ));
            }
            let pk = if let Some(sym) = k.as_symbol() {
                PropKey::Symbol(sym)
            } else {
                let s = rt.format_value(k);
                PropKey::Atom(rt.atoms.intern(&s))
            };
            if !seen.insert(pk) {
                return Err(VmError::TypeError(
                    "Proxy ownKeys trap returned duplicate keys".into(),
                ));
            }
            key_props.push(pk);
        }
        let target_keys = own_property_keys(rt, realm, target)?;
        let mut target_props = Vec::with_capacity(target_keys.len());
        for &tk in &target_keys {
            rt.push_root(tk);
            let pk = if let Some(sym) = tk.as_symbol() {
                PropKey::Symbol(sym)
            } else {
                let s = rt.format_value(tk);
                PropKey::Atom(rt.atoms.intern(&s))
            };
            target_props.push(pk);
        }
        let extensible = target_is_extensible(rt, realm, target)?;
        if !extensible {
            if keys.len() != target_props.len() {
                return Err(VmError::TypeError(
                    "Proxy ownKeys trap must return exactly the target's keys for a non-extensible target".into(),
                ));
            }
            for pk in &target_props {
                if !seen.contains(pk) {
                    return Err(VmError::TypeError(
                        "Proxy ownKeys trap omitted a key of a non-extensible target".into(),
                    ));
                }
            }
        } else {
            for &pk in &target_props {
                if let Some(desc) = target_own_desc(rt, realm, target, pk)? {
                    if !desc.configurable && !seen.contains(&pk) {
                        return Err(VmError::TypeError(
                            "Proxy ownKeys trap omitted a non-configurable target property".into(),
                        ));
                    }
                }
            }
        }
        Ok(keys)
    })();
    rt.pop_roots(root);
    res
}

pub fn proxy_get_proto(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
) -> Result<JsValue, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.roots.len();
    rt.push_root(target);
    rt.push_root(handler);
    let res = (|| -> Result<JsValue, VmError> {
        let trap = get_trap(rt, realm, handler, "getPrototypeOf")?;
        let Some(trap) = trap else {
            return target_get_prototype(rt, realm, target);
        };
        let out = rt.call_value(realm, trap, handler, &[target])?;
        rt.push_root(out);
        if !out.is_null() && !is_object_like(out) {
            return Err(VmError::TypeError(
                "getPrototypeOf trap must return an object or null".into(),
            ));
        }
        if !target_is_extensible(rt, realm, target)? {
            let target_proto = target_get_prototype(rt, realm, target)?;
            if !same_value(rt, out, target_proto) {
                return Err(VmError::TypeError(
                    "getPrototypeOf trap returned a different prototype for a non-extensible target".into(),
                ));
            }
        }
        Ok(out)
    })();
    rt.pop_roots(root);
    res
}

pub fn proxy_set_proto(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
    proto: JsValue,
) -> Result<bool, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.roots.len();
    rt.push_root(target);
    rt.push_root(handler);
    rt.push_root(proto);
    let res = (|| -> Result<bool, VmError> {
        let trap = get_trap(rt, realm, handler, "setPrototypeOf")?;
        let Some(trap) = trap else {
            return value_set_prototype(rt, realm, target, proto);
        };
        let out = rt.call_value(realm, trap, handler, &[target, proto])?;
        let ok = rt.is_truthy(out);
        if !ok {
            return Ok(false);
        }
        if !target_is_extensible(rt, realm, target)? {
            let target_proto = target_get_prototype(rt, realm, target)?;
            if !same_value(rt, proto, target_proto) {
                return Err(VmError::TypeError(
                    "setPrototypeOf trap returned true for a different prototype of a non-extensible target".into(),
                ));
            }
        }
        Ok(true)
    })();
    rt.pop_roots(root);
    res
}

fn push_string_exotic_keys(rt: &mut Runtime, string_val: JsValue, keys: &mut Vec<JsValue>) {
    let len = rt.string_len_utf16(string_val);
    for i in 0..len {
        let s = i.to_string();
        let k = rt.alloc_string_value(&s);
        rt.push_root(k);
        keys.push(k);
    }
    let length_key = JsValue::try_from_inline_ascii("length").unwrap();
    rt.push_root(length_key);
    keys.push(length_key);
}

pub(crate) fn own_property_keys(
    rt: &mut Runtime,
    realm: RealmId,
    target: JsValue,
) -> Result<Vec<JsValue>, VmError> {
    let mut keys = Vec::new();
    let root_mark = rt.roots.len();
    rt.push_root(target);
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            let res = proxy_own_keys(rt, realm, obj_id);
            rt.pop_roots(root_mark);
            return res;
        }
        if rt.is_module_namespace(realm, obj_id) {
            let mut names: Vec<Vec<u16>> = rt
                .heap
                .own_all_atoms(obj_id)
                .into_iter()
                .map(|atom| rt.atom_utf16_units(atom))
                .filter(|units| units.first() != Some(&0))
                .collect();
            names.sort();
            for name in names {
                let k = crate::string::alloc_js_string_utf16(rt, &name);
                rt.push_root(k);
                keys.push(k);
            }
        } else {
            let string_val = rt.string_wrapper_value(obj_id);
            if let Some(s) = string_val {
                push_string_exotic_keys(rt, s, &mut keys);
            }
            let atoms = rt.heap.own_all_atoms(obj_id);
            for a in atoms {
                let units = rt.atom_utf16_units(a);
                if units.first() == Some(&0) {
                    continue;
                }
                if let Some(s) = string_val {
                    let name = String::from_utf16_lossy(&units);
                    if name == "length"
                        || crate::heap::parse_canonical_index(&name)
                            .is_some_and(|idx| idx < rt.string_len_utf16(s))
                    {
                        continue;
                    }
                }
                let k = crate::string::alloc_js_string_utf16(rt, &units);
                rt.push_root(k);
                keys.push(k);
            }
        }
        for s in rt.heap.own_symbol_keys(obj_id) {
            keys.push(JsValue::from_symbol(s));
        }
    } else if let Some(arr_id) = target.as_array() {
        let len = rt.heap.arrays.get(arr_id.0).elements.len();
        for i in 0..len {
            if rt.heap.arrays.get(arr_id.0).is_hole(i) {
                continue;
            }
            let s = i.to_string();
            let k = rt.alloc_string_value(&s);
            rt.push_root(k);
            keys.push(k);
        }
        keys.push(JsValue::try_from_inline_ascii("length").unwrap());
        if let Some(p) = rt.heap.arrays.get(arr_id.0).props {
            let atoms = rt.heap.own_all_atoms(p);
            for a in atoms {
                let units = rt.atom_utf16_units(a);
                if units.first() == Some(&0) {
                    continue;
                }
                let name = String::from_utf16_lossy(&units);
                if name == "length" || crate::heap::parse_canonical_index(&name).is_some() {
                    continue;
                }
                let k = crate::string::alloc_js_string_utf16(rt, &units);
                rt.push_root(k);
                keys.push(k);
            }
            for s in rt.heap.own_symbol_keys(p) {
                keys.push(JsValue::from_symbol(s));
            }
        }
    } else if target.is_string() {
        push_string_exotic_keys(rt, target, &mut keys);
    } else if let Some(fid) = target.as_function() {
        let (proto_id, backing, name_deleted, length_deleted) = {
            let func = rt.heap.functions.get(fid.0);
            (
                func.proto_id,
                func.backing_object,
                func.name_deleted,
                func.length_deleted,
            )
        };
        let has_own_proto = rt.heap.protos[proto_id as usize].has_own_prototype();
        let backing_has_length = backing.is_some_and(|p| {
            rt.heap
                .lookup_own_property_entry(p, AtomId::LENGTH.into())
                .is_some()
        });
        let backing_has_name = backing.is_some_and(|p| {
            rt.heap
                .lookup_own_property_entry(p, AtomId::NAME.into())
                .is_some()
        });
        let mut synthetic = Vec::with_capacity(3);
        if !length_deleted && !backing_has_length {
            synthetic.push("length");
        }
        if !name_deleted && !backing_has_name {
            synthetic.push("name");
        }
        if has_own_proto {
            synthetic.push("prototype");
        }
        for name in synthetic {
            let k = rt.alloc_string_value(name);
            rt.push_root(k);
            keys.push(k);
        }
        if let Some(p) = backing {
            let atoms = rt.heap.own_all_atoms(p);
            for a in atoms {
                let units = rt.atom_utf16_units(a);
                if units.first() == Some(&0) {
                    continue;
                }
                if has_own_proto && units == "prototype".encode_utf16().collect::<Vec<u16>>() {
                    continue;
                }
                let k = crate::string::alloc_js_string_utf16(rt, &units);
                rt.push_root(k);
                keys.push(k);
            }
            for s in rt.heap.own_symbol_keys(p) {
                keys.push(JsValue::from_symbol(s));
            }
        }
    } else if let Some(nid) = target.as_native_fn() {
        let (backing, name_deleted, length_deleted) = match rt.heap.native_fn(nid) {
            Some(entry) => (
                entry.backing_object,
                entry.name_deleted,
                entry.length_deleted,
            ),
            None => (None, true, true),
        };
        let backing_has_length = backing.is_some_and(|p| {
            rt.heap
                .lookup_own_property_entry(p, AtomId::LENGTH.into())
                .is_some()
        });
        let backing_has_name = backing.is_some_and(|p| {
            rt.heap
                .lookup_own_property_entry(p, AtomId::NAME.into())
                .is_some()
        });
        if !backing_has_length && !length_deleted {
            let k = rt.alloc_string_value("length");
            rt.push_root(k);
            keys.push(k);
        }
        if !backing_has_name && !name_deleted {
            let k = rt.alloc_string_value("name");
            rt.push_root(k);
            keys.push(k);
        }
        if let Some(p) = backing {
            let atoms = rt.heap.own_all_atoms(p);
            for a in atoms {
                let units = rt.atom_utf16_units(a);
                if units.first() == Some(&0) {
                    continue;
                }
                let k = crate::string::alloc_js_string_utf16(rt, &units);
                rt.push_root(k);
                keys.push(k);
            }
            for s in rt.heap.own_symbol_keys(p) {
                keys.push(JsValue::from_symbol(s));
            }
        }
    } else if let Some(host_id) = target.as_host_object() {
        let pks = rt.host_own_keys(realm, host_id)?;
        for pk in pks {
            if let PropKey::Symbol(sym) = pk {
                rt.push_root(JsValue::from_symbol(sym));
            }
            let key = rt.prop_key_to_value(pk);
            rt.push_root(key);
            keys.push(key);
        }
    }
    rt.pop_roots(root_mark);
    Ok(keys)
}

pub fn proxy_get_own_property_descriptor(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
    key: PropKey,
) -> Result<JsValue, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.roots.len();
    root_prop_key(rt, key);
    rt.push_root(target);
    rt.push_root(handler);
    let res = (|| -> Result<JsValue, VmError> {
        let trap = get_trap(rt, realm, handler, "getOwnPropertyDescriptor")?;
        let Some(trap) = trap else {
            return match target_own_desc(rt, realm, target, key)? {
                Some(desc) => Ok(descriptor_to_js(rt, realm, &desc)),
                None => Ok(JsValue::UNDEFINED),
            };
        };
        let key_val = prop_key_to_value(rt, key);
        rt.push_root(key_val);
        let trap_res = rt.call_value(realm, trap, handler, &[target, key_val])?;
        rt.push_root(trap_res);
        if !trap_res.is_undefined() && !is_object_like(trap_res) {
            return Err(VmError::TypeError(
                "getOwnPropertyDescriptor trap must return an object or undefined".into(),
            ));
        }
        let target_desc = target_own_desc(rt, realm, target, key)?;
        if trap_res.is_undefined() {
            if let Some(target_desc) = target_desc {
                if !target_desc.configurable {
                    return Err(VmError::TypeError(
                        "getOwnPropertyDescriptor trap cannot report undefined for a non-configurable property".into(),
                    ));
                }
                if !target_is_extensible(rt, realm, target)? {
                    return Err(VmError::TypeError(
                        "getOwnPropertyDescriptor trap cannot report undefined for a property of a non-extensible target".into(),
                    ));
                }
            }
            return Ok(JsValue::UNDEFINED);
        }
        let result_desc = parse_property_descriptor(rt, realm, trap_res)?;
        let complete = complete_descriptor(&result_desc);
        rt.push_root(complete.value);
        rt.push_root(complete.get);
        rt.push_root(complete.set);
        let extensible = target_is_extensible(rt, realm, target)?;
        if !is_compatible_descriptor(rt, extensible, &complete, target_desc.as_ref()) {
            return Err(VmError::TypeError(
                "getOwnPropertyDescriptor trap returned an incompatible descriptor".into(),
            ));
        }
        if !complete.configurable {
            match target_desc {
                None => {
                    return Err(VmError::TypeError(
                        "getOwnPropertyDescriptor trap cannot report a non-configurable property that does not exist on the target".into(),
                    ));
                }
                Some(ref target_desc) => {
                    if target_desc.configurable {
                        return Err(VmError::TypeError(
                            "getOwnPropertyDescriptor trap cannot report a configurable target property as non-configurable".into(),
                        ));
                    }
                    if !complete.is_accessor()
                        && !complete.writable
                        && !target_desc.is_accessor()
                        && target_desc.writable
                    {
                        return Err(VmError::TypeError(
                            "getOwnPropertyDescriptor trap cannot report a writable target property as non-writable".into(),
                        ));
                    }
                }
            }
        }
        Ok(descriptor_to_js(rt, realm, &complete))
    })();
    rt.pop_roots(root);
    res
}

fn apply_own_descriptor(
    rt: &mut Runtime,
    obj: ObjectId,
    key: PropKey,
    desc: &PropDescriptor,
    current: Option<&PropDescriptor>,
) {
    let cur_accessor = current.is_some_and(|c| c.is_accessor());
    let desc_accessor = desc.is_accessor();
    let desc_data = desc.is_data();
    let target_accessor = if desc_accessor {
        true
    } else if desc_data {
        false
    } else {
        cur_accessor
    };
    let enumerable = if desc.has_enumerable {
        desc.enumerable
    } else {
        current.map(|c| c.enumerable).unwrap_or(false)
    };
    let configurable = if desc.has_configurable {
        desc.configurable
    } else {
        current.map(|c| c.configurable).unwrap_or(false)
    };
    if target_accessor {
        let get = if desc.has_get {
            desc.get
        } else if cur_accessor {
            current.unwrap().get
        } else {
            JsValue::UNDEFINED
        };
        let set = if desc.has_set {
            desc.set
        } else if cur_accessor {
            current.unwrap().set
        } else {
            JsValue::UNDEFINED
        };
        let acc = rt.heap.alloc_accessor(get, set);
        let mut flags = PropertyFlags::ACCESSOR;
        if enumerable {
            flags |= PropertyFlags::ENUMERABLE;
        }
        if configurable {
            flags |= PropertyFlags::CONFIGURABLE;
        }
        rt.heap.set_own_property_with_flags(
            obj,
            key,
            JsValue::from_accessor(acc),
            PropertyFlags(flags),
        );
    } else {
        let value = if desc.has_value {
            desc.value
        } else if cur_accessor {
            JsValue::UNDEFINED
        } else {
            current.map(|c| c.value).unwrap_or(JsValue::UNDEFINED)
        };
        let writable = if desc.has_writable {
            desc.writable
        } else if cur_accessor {
            false
        } else {
            current.map(|c| c.writable).unwrap_or(false)
        };
        let mut flags = 0u8;
        if writable {
            flags |= PropertyFlags::WRITABLE;
        }
        if enumerable {
            flags |= PropertyFlags::ENUMERABLE;
        }
        if configurable {
            flags |= PropertyFlags::CONFIGURABLE;
        }
        rt.heap
            .set_own_property_with_flags(obj, key, value, PropertyFlags(flags));
    }
}

fn apply_define_on_object(
    rt: &mut Runtime,
    realm: RealmId,
    obj: ObjectId,
    key: PropKey,
    desc: &PropDescriptor,
) -> bool {
    if rt.is_module_namespace(realm, obj) {
        let Some(current) = object_own_desc(rt, obj, key) else {
            return false;
        };
        if desc.has_configurable && desc.configurable {
            return false;
        }
        if desc.has_enumerable && !desc.enumerable {
            return false;
        }
        if desc.is_accessor() {
            return false;
        }
        if desc.has_writable && !desc.writable {
            return false;
        }
        if desc.has_value && !same_value(rt, desc.value, current.value) {
            return false;
        }
        return true;
    }
    if let Some(s) = rt.string_wrapper_value(obj) {
        if rt.string_own_key_exists(s, key) {
            let Some(current) = string_own_desc(rt, s, key) else {
                return false;
            };
            return is_compatible_descriptor(rt, true, desc, Some(&current));
        }
    }
    let current = object_own_desc(rt, obj, key);
    if current.is_none() {
        if !rt.heap.is_extensible(obj) {
            return false;
        }
    } else if !is_compatible_descriptor(rt, true, desc, current.as_ref()) {
        return false;
    }
    apply_own_descriptor(rt, obj, key, desc, current.as_ref());
    true
}

fn apply_define_on_array(
    rt: &mut Runtime,
    realm: RealmId,
    arr_id: crate::arena::ArrayId,
    key: PropKey,
    desc: &PropDescriptor,
) -> bool {
    let frozen = rt.heap.arrays.get(arr_id.0).frozen;
    if key == PropKey::Atom(AtomId::LENGTH) {
        let current = array_own_desc(rt, arr_id, key);
        if !is_compatible_descriptor(rt, true, desc, current.as_ref()) {
            return false;
        }
        if desc.is_accessor() {
            return false;
        }
        if let Some(value) = desc.has_value.then_some(desc.value) {
            let n = value.to_number_lossy();
            if !n.is_finite() || n < 0.0 || n.fract() != 0.0 || n > u32::MAX as f64 {
                return false;
            }
            let new_len = n as usize;
            rt.heap.arrays.get_mut(arr_id.0).set_len(new_len);
        }
        if desc.has_writable && !desc.writable {
            rt.heap.arrays.get_mut(arr_id.0).frozen = true;
        }
        return true;
    }
    if let PropKey::Atom(atom) = key {
        if let Some(idx) = crate::heap::parse_canonical_index(rt.atoms.get(atom)) {
            let len = rt.heap.arrays.get(arr_id.0).elements.len();
            let current = array_own_desc(rt, arr_id, key);
            if current.is_none() && frozen {
                return false;
            }
            if let Some(current) = &current {
                if !is_compatible_descriptor(rt, true, desc, Some(current)) {
                    return false;
                }
            }
            if desc.is_accessor() {
                let props = rt.heap.ensure_array_backing_object(arr_id);
                return apply_define_on_object(rt, realm, props, key, desc);
            }
            if idx < len {
                if let Some(value) = desc.has_value.then_some(desc.value) {
                    rt.heap.write_barrier(value);
                    rt.heap.arrays.get_mut(arr_id.0).set_index(idx, value);
                }
                if desc.has_writable && !desc.writable {
                    rt.heap.arrays.get_mut(arr_id.0).frozen = true;
                }
                return true;
            }
            if frozen {
                return false;
            }
            if desc.has_value || desc.has_writable {
                let value = if desc.has_value {
                    desc.value
                } else {
                    JsValue::UNDEFINED
                };
                rt.heap.write_barrier(value);
                rt.heap.arrays.get_mut(arr_id.0).set_index(idx, value);
                if desc.has_writable && !desc.writable {
                    rt.heap.arrays.get_mut(arr_id.0).frozen = true;
                }
                return true;
            }
            return true;
        }
    }
    if frozen && rt.heap.arrays.get(arr_id.0).props.is_none() {
        return false;
    }
    let props = rt.heap.ensure_array_backing_object(arr_id);
    let _ = realm;
    apply_define_on_object(rt, realm, props, key, desc)
}

pub(crate) fn proxy_define_property(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
    key: PropKey,
    desc: &PropDescriptor,
) -> Result<bool, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.roots.len();
    root_prop_key(rt, key);
    rt.push_root(target);
    rt.push_root(handler);
    rt.push_root(desc.value);
    rt.push_root(desc.get);
    rt.push_root(desc.set);
    let res = (|| -> Result<bool, VmError> {
        let trap = get_trap(rt, realm, handler, "defineProperty")?;
        let Some(trap) = trap else {
            return define_property_on_target(rt, realm, target, key, desc);
        };
        let key_val = prop_key_to_value(rt, key);
        rt.push_root(key_val);
        let desc_val = descriptor_to_js(rt, realm, desc);
        rt.push_root(desc_val);
        let out = rt.call_value(realm, trap, handler, &[target, key_val, desc_val])?;
        let ok = rt.is_truthy(out);
        if !ok {
            return Ok(false);
        }
        let target_desc = target_own_desc(rt, realm, target, key)?;
        let extensible = target_is_extensible(rt, realm, target)?;
        let setting_config_false = desc.has_configurable && !desc.configurable;
        match target_desc {
            None => {
                if !extensible {
                    return Err(VmError::TypeError(
                        "Proxy defineProperty trap cannot report success for a non-extensible target".into(),
                    ));
                }
                if setting_config_false {
                    return Err(VmError::TypeError(
                        "Proxy defineProperty trap cannot report a new non-configurable property"
                            .into(),
                    ));
                }
            }
            Some(ref target_desc) => {
                if !is_compatible_descriptor(rt, extensible, desc, Some(target_desc)) {
                    return Err(VmError::TypeError(
                        "Proxy defineProperty trap returned an incompatible descriptor".into(),
                    ));
                }
                if setting_config_false && target_desc.configurable {
                    return Err(VmError::TypeError(
                        "Proxy defineProperty trap cannot report a configurable target property as non-configurable".into(),
                    ));
                }
                if !target_desc.is_accessor()
                    && !target_desc.configurable
                    && target_desc.writable
                    && desc.has_writable
                    && !desc.writable
                {
                    return Err(VmError::TypeError(
                        "Proxy defineProperty trap cannot make a writable target property non-writable".into(),
                    ));
                }
            }
        }
        Ok(true)
    })();
    rt.pop_roots(root);
    res
}

pub(crate) fn define_property_on_target(
    rt: &mut Runtime,
    realm: RealmId,
    target: JsValue,
    key: PropKey,
    desc: &PropDescriptor,
) -> Result<bool, VmError> {
    if let Some(fid) = target.as_function() {
        if key == PropKey::Atom(AtomId::PROTOTYPE) && rt.function_has_own_prototype(fid) {
            let Some(current) = target_own_desc(rt, realm, target, key)? else {
                return Ok(false);
            };
            if !is_compatible_descriptor(rt, true, desc, Some(&current)) {
                return Ok(false);
            }
            if desc.has_value {
                let Some(obj) = desc.value.as_object() else {
                    return Ok(false);
                };
                rt.heap.write_barrier(JsValue::from_object(obj));
                rt.heap.functions.get_mut(fid.0).prototype_prop = Some(obj);
            }
            if desc.has_writable && !desc.writable {
                rt.heap.functions.get_mut(fid.0).prototype_writable = false;
            }
            return Ok(true);
        }
    }
    if let Some(host_id) = target.as_host_object() {
        let host_desc = host_descriptor_from_prop_descriptor(desc);
        return rt.host_define_own_property(realm, host_id, key, &host_desc);
    }
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            return proxy_define_property(rt, realm, obj_id, key, desc);
        }
        return Ok(apply_define_on_object(rt, realm, obj_id, key, desc));
    }
    if let Some(arr_id) = target.as_array() {
        return Ok(apply_define_on_array(rt, realm, arr_id, key, desc));
    }
    if let Some(nid) = target.as_native_fn() {
        if rt.heap.native_fn(nid).is_none() {
            return Ok(false);
        }
        rt.materialize_native_fn_property(realm, nid, key);
        let obj_proto = rt.realms[realm.0 as usize].object_proto;
        let backing = rt.heap.ensure_native_backing_object(nid, obj_proto);
        return Ok(apply_define_on_object(rt, realm, backing, key, desc));
    }
    if let Some(props) = rt.ensure_define_target(realm, target) {
        return Ok(apply_define_on_object(rt, realm, props, key, desc));
    }
    Ok(false)
}

pub fn proxy_is_extensible(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
) -> Result<bool, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.roots.len();
    rt.push_root(target);
    rt.push_root(handler);
    let res = (|| -> Result<bool, VmError> {
        let trap = get_trap(rt, realm, handler, "isExtensible")?;
        let Some(trap) = trap else {
            return target_is_extensible(rt, realm, target);
        };
        let out = rt.call_value(realm, trap, handler, &[target])?;
        let trap_result = rt.is_truthy(out);
        let target_result = target_is_extensible(rt, realm, target)?;
        if trap_result != target_result {
            return Err(VmError::TypeError(
                "Proxy isExtensible trap result must match the target".into(),
            ));
        }
        Ok(trap_result)
    })();
    rt.pop_roots(root);
    res
}

pub fn proxy_prevent_extensions(
    rt: &mut Runtime,
    realm: RealmId,
    proxy_id: ObjectId,
) -> Result<bool, VmError> {
    let (target, handler) = require_live_proxy(rt, proxy_id)?;
    let root = rt.roots.len();
    rt.push_root(target);
    rt.push_root(handler);
    let res = (|| -> Result<bool, VmError> {
        let trap = get_trap(rt, realm, handler, "preventExtensions")?;
        let Some(trap) = trap else {
            return target_prevent_extensions(rt, realm, target);
        };
        let out = rt.call_value(realm, trap, handler, &[target])?;
        let ok = rt.is_truthy(out);
        if ok && target_is_extensible(rt, realm, target)? {
            return Err(VmError::TypeError(
                "Proxy preventExtensions trap cannot report success while the target remains extensible".into(),
            ));
        }
        Ok(ok)
    })();
    rt.pop_roots(root);
    res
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
    let root_mark = rt.roots.len();
    let proxy_obj = alloc_proxy(rt, target, handler)?;
    let proxy_val = JsValue::from_object(proxy_obj);
    rt.push_root(proxy_val);
    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    let res = rt.heap.alloc_object(Some(obj_proto));
    let res_val = JsValue::from_object(res);
    rt.push_root(res_val);
    let p_atom = rt.intern("proxy");
    let r_atom = rt.intern("revoke");
    rt.heap.set_own_property(res, p_atom, proxy_val);
    let revoke_fn = rt.heap.register_native_fn(r_atom, revoke_proxy_fn);
    let rv_val = JsValue::from_native_fn(revoke_fn);
    rt.push_root(rv_val);
    let backing = rt.heap.ensure_native_backing_object(revoke_fn, obj_proto);
    let target_slot = rt.intern("__proxy");
    rt.heap.set_own_property(backing, target_slot, proxy_val);
    // Capture via a tiny JS closure so revoke() holds a reference to `proxy_obj` cleanly.
    let helper_atom = rt.intern("__revoke_proxy_obj");
    rt.set_global(realm, helper_atom, rv_val);
    let p_tmp = rt.intern("__tmp_proxy");
    rt.set_global(realm, p_tmp, proxy_val);
    let closure_res = rt.eval_script(
        realm,
        "(function(fn, p){ return function(){ fn(p); }; })(__revoke_proxy_obj, __tmp_proxy)",
        false,
    );
    rt.set_global(realm, helper_atom, JsValue::UNDEFINED);
    rt.set_global(realm, p_tmp, JsValue::UNDEFINED);
    let result = match closure_res {
        Ok(closure) => {
            rt.push_root(closure);
            rt.heap.set_own_property(res, r_atom, closure);
            Ok(res_val)
        }
        Err(e) => Err(e),
    };
    rt.pop_roots(root_mark);
    result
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
    if is_object_like(v) {
        Ok(v)
    } else {
        Err(VmError::TypeError(format!(
            "Reflect.{op} called on non-object"
        )))
    }
}

fn extract_arg_list(
    rt: &mut Runtime,
    realm: RealmId,
    val: JsValue,
    op: &str,
) -> Result<Vec<JsValue>, VmError> {
    if let Some(arr_id) = val.as_array() {
        let elements = rt.heap.arrays.get(arr_id.0).elements.clone();
        for &v in &elements {
            rt.push_root(v);
        }
        return Ok(elements);
    }
    if let Some(obj_id) = val.as_object() {
        let len_val = rt.get_object_prop_with_getter(realm, obj_id, AtomId::LENGTH.into())?;
        let n = len_val.to_number_lossy();
        if !n.is_finite() || n <= 0.0 {
            return Ok(Vec::new());
        }
        let len = n.min(1_000_000.0) as usize;
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            let key = rt.atoms.intern(&i.to_string());
            let v = rt.get_object_prop_with_getter(realm, obj_id, key.into())?;
            rt.push_root(v);
            out.push(v);
        }
        return Ok(out);
    }
    Err(VmError::TypeError(format!(
        "Reflect.{op} arguments list must be an object"
    )))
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
    let root = rt.roots.len();
    root_prop_key(rt, key);
    rt.push_root(target);
    rt.push_root(receiver);
    let res = (|| -> Result<JsValue, VmError> {
        if let Some(obj_id) = target.as_object() {
            if get_proxy(rt, obj_id).is_some() {
                return proxy_get(rt, realm, obj_id, key, receiver);
            }
        }
        forward_get(rt, realm, target, key, receiver)
    })();
    rt.pop_roots(root);
    res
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
    let root = rt.roots.len();
    root_prop_key(rt, key);
    rt.push_root(target);
    rt.push_root(val);
    rt.push_root(receiver);
    let res = (|| -> Result<bool, VmError> {
        if let Some(obj_id) = target.as_object() {
            if get_proxy(rt, obj_id).is_some() {
                return proxy_set(rt, realm, obj_id, key, val, receiver);
            }
        }
        forward_set(rt, realm, target, key, val, receiver)
    })();
    rt.pop_roots(root);
    res.map(JsValue::from_bool)
}

fn reflect_has(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "has")?;
    let key = rt.value_to_prop_key(args.get(1).copied().unwrap_or(JsValue::UNDEFINED));
    let root = rt.roots.len();
    root_prop_key(rt, key);
    rt.push_root(target);
    let res = (|| -> Result<bool, VmError> {
        if let Some(obj_id) = target.as_object() {
            if get_proxy(rt, obj_id).is_some() {
                return proxy_has(rt, realm, obj_id, key);
            }
        }
        has_target_property(rt, realm, target, key)
    })();
    rt.pop_roots(root);
    res.map(JsValue::from_bool)
}

fn reflect_delete_property(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "deleteProperty")?;
    let key = rt.value_to_prop_key(args.get(1).copied().unwrap_or(JsValue::UNDEFINED));
    let root = rt.roots.len();
    root_prop_key(rt, key);
    rt.push_root(target);
    let res = (|| -> Result<bool, VmError> {
        if let Some(obj_id) = target.as_object() {
            if get_proxy(rt, obj_id).is_some() {
                return proxy_delete(rt, realm, obj_id, key);
            }
        }
        target_delete(rt, realm, target, key)
    })();
    rt.pop_roots(root);
    res.map(JsValue::from_bool)
}

fn reflect_own_keys(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "ownKeys")?;
    let root = rt.roots.len();
    rt.push_root(target);
    let res = (|| -> Result<Vec<JsValue>, VmError> {
        if let Some(obj_id) = target.as_object() {
            if get_proxy(rt, obj_id).is_some() {
                return proxy_own_keys(rt, realm, obj_id);
            }
        }
        own_property_keys(rt, realm, target)
    })();
    let keys = match res {
        Ok(keys) => keys,
        Err(e) => {
            rt.pop_roots(root);
            return Err(e);
        }
    };
    for &k in &keys {
        rt.push_root(k);
    }
    let arr = JsValue::from_array(rt.heap.alloc_array(keys));
    rt.pop_roots(root);
    Ok(arr)
}

fn reflect_get_prototype_of(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "getPrototypeOf")?;
    let root = rt.roots.len();
    rt.push_root(target);
    let res = (|| -> Result<JsValue, VmError> {
        if let Some(obj_id) = target.as_object() {
            if get_proxy(rt, obj_id).is_some() {
                return proxy_get_proto(rt, realm, obj_id);
            }
        }
        target_get_prototype(rt, realm, target)
    })();
    rt.pop_roots(root);
    res
}

fn reflect_set_prototype_of(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "setPrototypeOf")?;
    let proto = args.get(1).copied().unwrap_or(JsValue::NULL);
    if !proto.is_null() && !is_object_like(proto) {
        return Err(VmError::TypeError(
            "prototype must be an object or null".into(),
        ));
    }
    let root = rt.roots.len();
    rt.push_root(target);
    rt.push_root(proto);
    let res = (|| -> Result<bool, VmError> {
        if let Some(obj_id) = target.as_object() {
            if get_proxy(rt, obj_id).is_some() {
                return proxy_set_proto(rt, realm, obj_id, proto);
            }
        }
        value_set_prototype(rt, realm, target, proto)
    })();
    rt.pop_roots(root);
    res.map(JsValue::from_bool)
}

fn reflect_apply(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let this_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let list_val = args.get(2).copied().unwrap_or(JsValue::UNDEFINED);
    if !rt.is_callable_value(target) {
        return Err(VmError::TypeError(
            "Reflect.apply target is not callable".into(),
        ));
    }
    let root = rt.roots.len();
    rt.push_root(target);
    rt.push_root(this_arg);
    rt.push_root(list_val);
    let res = (|| -> Result<JsValue, VmError> {
        let arg_list = extract_arg_list(rt, realm, list_val, "apply")?;
        rt.call_value(realm, target, this_arg, &arg_list)
    })();
    rt.pop_roots(root);
    res
}

fn construct_value(
    rt: &mut Runtime,
    realm: RealmId,
    target: JsValue,
    args: &[JsValue],
    new_target: JsValue,
) -> Result<JsValue, VmError> {
    if let Some(obj_id) = target.as_object() {
        if get_proxy(rt, obj_id).is_some() {
            return proxy_construct_with_new_target(rt, realm, obj_id, args, new_target);
        }
    }
    if let Some(host_id) = target.as_host_object() {
        if !rt.host_is_constructor(host_id) {
            return Err(VmError::TypeError(
                "Reflect.construct target is not a constructor".into(),
            ));
        }
        return rt.host_construct_object(realm, host_id, args, new_target);
    }
    if !is_constructor_value(rt, target) {
        return Err(VmError::TypeError(
            "Reflect.construct target is not a constructor".into(),
        ));
    }
    let root = rt.roots.len();
    rt.push_root(target);
    rt.push_root(new_target);
    for &a in args {
        rt.push_root(a);
    }
    let helper = rt.intern("__reflect_ctor");
    let helper_args = rt.intern("__reflect_args");
    rt.set_global(realm, helper, target);
    let arr_val = JsValue::from_array(rt.heap.alloc_array(args.to_vec()));
    rt.set_global(realm, helper_args, arr_val);
    let res = rt.eval_script(realm, "new __reflect_ctor(...__reflect_args)", false);
    rt.set_global(realm, helper, JsValue::UNDEFINED);
    rt.set_global(realm, helper_args, JsValue::UNDEFINED);
    let result = res?;
    let proto_res = if !same_value(rt, new_target, target) && result.is_object() {
        get_new_target_prototype(rt, realm, new_target)
    } else {
        Ok(None)
    };
    let out = match proto_res {
        Ok(Some(proto_val)) => {
            if let (Some(proto_id), Some(obj_id)) = (proto_val.as_object(), result.as_object()) {
                rt.heap.set_object_prototype(obj_id, Some(proto_id));
            }
            Ok(result)
        }
        Ok(None) => Ok(result),
        Err(e) => Err(e),
    };
    rt.pop_roots(root);
    out
}

fn get_new_target_prototype(
    rt: &mut Runtime,
    realm: RealmId,
    new_target: JsValue,
) -> Result<Option<JsValue>, VmError> {
    if let Some(obj_id) = new_target.as_object() {
        let proto = rt.get_object_prop_with_getter(realm, obj_id, AtomId::PROTOTYPE.into())?;
        return Ok(if proto.is_object() { Some(proto) } else { None });
    }
    if new_target.is_function() {
        let key = PropKey::Atom(AtomId::PROTOTYPE);
        let proto = forward_get(rt, realm, new_target, key, new_target)?;
        return Ok(if proto.is_object() { Some(proto) } else { None });
    }
    if let Some(host_id) = new_target.as_host_object() {
        let proto = rt.host_get_prop(realm, host_id, AtomId::PROTOTYPE.into())?;
        return Ok(if proto.is_object() { Some(proto) } else { None });
    }
    Ok(None)
}

fn reflect_construct(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let list_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let new_target = args.get(2).copied().unwrap_or(target);
    if !is_constructor_value(rt, target) {
        return Err(VmError::TypeError(
            "Reflect.construct target is not a constructor".into(),
        ));
    }
    if !is_constructor_value(rt, new_target) {
        return Err(VmError::TypeError(
            "Reflect.construct newTarget is not a constructor".into(),
        ));
    }
    if !is_object_like(list_val) {
        return Err(VmError::TypeError(
            "Reflect.construct arguments list must be an object".into(),
        ));
    }
    let root = rt.roots.len();
    rt.push_root(target);
    rt.push_root(list_val);
    rt.push_root(new_target);
    let res = (|| -> Result<JsValue, VmError> {
        let arg_list = extract_arg_list(rt, realm, list_val, "construct")?;
        construct_value(rt, realm, target, &arg_list, new_target)
    })();
    rt.pop_roots(root);
    res
}

fn reflect_define_property(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "defineProperty")?;
    let key = rt.value_to_prop_key(args.get(1).copied().unwrap_or(JsValue::UNDEFINED));
    let desc_val = args.get(2).copied().unwrap_or(JsValue::UNDEFINED);
    let desc = parse_property_descriptor(rt, realm, desc_val)?;
    let root = rt.roots.len();
    root_prop_key(rt, key);
    rt.push_root(target);
    rt.push_root(desc.value);
    rt.push_root(desc.get);
    rt.push_root(desc.set);
    let res = define_property_on_target(rt, realm, target, key, &desc);
    rt.pop_roots(root);
    res.map(JsValue::from_bool)
}

fn reflect_get_own_property_descriptor(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "getOwnPropertyDescriptor")?;
    let key = rt.value_to_prop_key(args.get(1).copied().unwrap_or(JsValue::UNDEFINED));
    let root = rt.roots.len();
    root_prop_key(rt, key);
    rt.push_root(target);
    let res = (|| -> Result<JsValue, VmError> {
        if let Some(obj_id) = target.as_object() {
            if get_proxy(rt, obj_id).is_some() {
                return proxy_get_own_property_descriptor(rt, realm, obj_id, key);
            }
        }
        match target_own_desc(rt, realm, target, key)? {
            Some(desc) => Ok(descriptor_to_js(rt, realm, &desc)),
            None => Ok(JsValue::UNDEFINED),
        }
    })();
    rt.pop_roots(root);
    res
}

fn reflect_is_extensible(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "isExtensible")?;
    let root = rt.roots.len();
    rt.push_root(target);
    let res = (|| -> Result<bool, VmError> {
        if let Some(obj_id) = target.as_object() {
            if get_proxy(rt, obj_id).is_some() {
                return proxy_is_extensible(rt, realm, obj_id);
            }
        }
        target_is_extensible(rt, realm, target)
    })();
    rt.pop_roots(root);
    res.map(JsValue::from_bool)
}

fn reflect_prevent_extensions(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let target = require_obj_arg(args, "preventExtensions")?;
    let root = rt.roots.len();
    rt.push_root(target);
    let res = (|| -> Result<bool, VmError> {
        if let Some(obj_id) = target.as_object() {
            if get_proxy(rt, obj_id).is_some() {
                return proxy_prevent_extensions(rt, realm, obj_id);
            }
        }
        target_prevent_extensions(rt, realm, target)
    })();
    rt.pop_roots(root);
    res.map(JsValue::from_bool)
}
