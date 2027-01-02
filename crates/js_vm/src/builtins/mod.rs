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
    let atom = rt.atoms.intern(name);
    let nf = rt.heap.register_native_fn(atom, func);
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
