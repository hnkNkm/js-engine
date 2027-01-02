pub mod array;
pub mod bigint;
pub mod clone;
pub mod collections;
pub mod date;
pub mod error;
pub mod function;
pub mod generator;
pub mod json;
pub mod number_math;
pub mod object;
pub mod promise;
pub mod proxy_reflect;
pub mod regexp;
pub mod string;
pub mod symbol;
pub mod typed_array;
pub mod uri;
pub mod weak;

use js_common::AtomId;

use crate::arena::{ObjectId, RealmId};
use crate::embedder::VmError;
use crate::heap::NativeFn;
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

pub fn define_method(rt: &mut Runtime, obj: ObjectId, name: &str, func: NativeFn) {
    define_method_with_length(rt, obj, name, func, 0);
}

pub fn define_method_with_length(
    rt: &mut Runtime,
    obj: ObjectId,
    name: &str,
    func: NativeFn,
    length: u8,
) {
    let atom = rt.atoms.intern(name);
    let nf = rt.heap.register_native_fn(atom, func);
    rt.heap.set_native_fn_length(nf, length);
    rt.heap.set_own_property_with_flags(
        obj,
        atom.into(),
        JsValue::from_native_fn(nf),
        PropertyFlags::BUILTIN_METHOD,
    );
}

pub fn define_method_atom(rt: &mut Runtime, obj: ObjectId, atom: AtomId, func: NativeFn) {
    let nf = rt.heap.register_native_fn(atom, func);
    rt.heap.set_own_property_with_flags(
        obj,
        atom.into(),
        JsValue::from_native_fn(nf),
        PropertyFlags::BUILTIN_METHOD,
    );
}

pub fn install_default_builtins(rt: &mut Runtime, realm: RealmId) {
    // console.log (host-style global: non-enumerable, writable, configurable)
    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    let console_obj = rt.heap.alloc_object(Some(obj_proto));
    define_method_atom(rt, console_obj, AtomId::LOG, native_console_log);
    rt.set_global(realm, AtomId::CONSOLE, JsValue::from_object(console_obj));

    // globalThis is a writable/configurable non-enumerable property.
    let global_obj = rt.realms[realm.0 as usize].global_object;
    rt.set_global(realm, AtomId::GLOBAL_THIS, JsValue::from_object(global_obj));

    // undefined / NaN / Infinity are non-writable, non-enumerable, non-configurable.
    rt.heap.set_own_property_with_flags(
        global_obj,
        AtomId::UNDEFINED.into(),
        JsValue::UNDEFINED,
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        global_obj,
        AtomId::NAN.into(),
        JsValue::NAN,
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        global_obj,
        AtomId::INFINITY.into(),
        JsValue::from_f64(f64::INFINITY),
        PropertyFlags::NON_ENUM_CONST,
    );

    error::install(rt, realm);
    function::install(rt, realm);
    generator::install(rt, realm);
    object::install(rt, realm);
    array::install(rt, realm);
    string::install(rt, realm);
    number_math::install(rt, realm);
    bigint::install(rt, realm);
    date::install(rt, realm);
    uri::install(rt, realm);
    symbol::install(rt, realm);
    json::install(rt, realm);
    promise::install(rt, realm);
    regexp::install(rt, realm);
    collections::install(rt, realm);
    weak::install(rt, realm);
    proxy_reflect::install(rt, realm);
    typed_array::install(rt, realm);
    clone::install(rt, realm);

    // Host-driven timers: the engine never keeps its own timer loop. The delay
    // argument is advisory and the callback is scheduled through HostHooks.
    rt.define_global_fn(realm, "setTimeout", global_set_timeout);
    rt.define_global_fn(realm, "clearTimeout", global_clear_timeout);
}

fn global_set_timeout(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let callback = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let id = rt.schedule_task(realm, callback)?;
    Ok(JsValue::from_number(id as f64))
}

fn global_clear_timeout(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(value) = args.first().copied() else {
        return Ok(JsValue::UNDEFINED);
    };
    let id = if let Some(i) = value.as_int32() {
        if i >= 0 {
            Some(i as u64)
        } else {
            None
        }
    } else {
        let n = value.to_number_lossy();
        if n.is_finite() && n >= 0.0 && n <= u64::MAX as f64 {
            Some(n.trunc() as u64)
        } else {
            None
        }
    };
    if let Some(id) = id {
        let _ = rt.cancel_task(realm, id);
    }
    Ok(JsValue::UNDEFINED)
}

fn native_console_log(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let mut parts = Vec::with_capacity(args.len());
    for &arg in args {
        parts.push(rt.format_value(arg));
    }
    let line = parts.join(" ");
    rt.hooks.console_log(&line);
    Ok(JsValue::UNDEFINED)
}
