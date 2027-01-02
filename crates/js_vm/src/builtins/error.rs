use js_common::AtomId;

use crate::arena::{ObjectId, RealmId};
use crate::builtins::define_method_atom;
use crate::embedder::VmError;
use crate::heap::{ExoticData, NativeFn};
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let r = &rt.realms[realm.0 as usize];
    let error_proto = r.error_proto;
    let type_proto = r.type_error_proto;
    let ref_proto = r.reference_error_proto;
    let syn_proto = r.syntax_error_proto;
    let range_proto = r.range_error_proto;
    let uri_proto = r.uri_error_proto;
    let eval_proto = r.eval_error_proto;
    let agg_proto = r.aggregate_error_proto;
    let obj_proto = r.object_proto;

    define_method_atom(rt, error_proto, AtomId::TO_STRING, error_to_string);
    let err_name = rt.alloc_string_value("Error");
    rt.heap.set_own_property_with_flags(
        error_proto,
        AtomId::NAME.into(),
        err_name,
        PropertyFlags::BUILTIN_METHOD,
    );
    rt.heap.set_own_property_with_flags(
        error_proto,
        AtomId::MESSAGE.into(),
        JsValue::EMPTY_STR,
        PropertyFlags::BUILTIN_METHOD,
    );

    install_error_ctor(
        rt,
        realm,
        obj_proto,
        AtomId::ERROR,
        error_proto,
        "Error",
        ctor_error,
    );
    install_error_ctor(
        rt,
        realm,
        obj_proto,
        AtomId::TYPE_ERROR,
        type_proto,
        "TypeError",
        ctor_type_error,
    );
    install_error_ctor(
        rt,
        realm,
        obj_proto,
        AtomId::REFERENCE_ERROR,
        ref_proto,
        "ReferenceError",
        ctor_reference_error,
    );
    install_error_ctor(
        rt,
        realm,
        obj_proto,
        AtomId::SYNTAX_ERROR,
        syn_proto,
        "SyntaxError",
        ctor_syntax_error,
    );
    install_error_ctor(
        rt,
        realm,
        obj_proto,
        AtomId::RANGE_ERROR,
        range_proto,
        "RangeError",
        ctor_range_error,
    );
    install_error_ctor(
        rt,
        realm,
        obj_proto,
        AtomId::URI_ERROR,
        uri_proto,
        "URIError",
        ctor_uri_error,
    );
    install_error_ctor(
        rt,
        realm,
        obj_proto,
        AtomId::EVAL_ERROR,
        eval_proto,
        "EvalError",
        ctor_eval_error,
    );
    let agg_atom = rt.atoms.intern("AggregateError");
    install_error_ctor(
        rt,
        realm,
        obj_proto,
        agg_atom,
        agg_proto,
        "AggregateError",
        ctor_aggregate_error,
    );
}

fn install_error_ctor(
    rt: &mut Runtime,
    realm: RealmId,
    obj_proto: ObjectId,
    name_atom: AtomId,
    proto: ObjectId,
    label: &str,
    ctor: NativeFn,
) {
    let name_val = rt.alloc_string_value(label);
    rt.heap.set_own_property_with_flags(
        proto,
        AtomId::NAME.into(),
        name_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    let nf_id = rt.heap.register_native_ctor(name_atom, ctor);
    let ctor_val = JsValue::from_native_fn(nf_id);
    let backing = rt.heap.ensure_native_backing_object(nf_id, obj_proto);
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        proto,
        AtomId::CONSTRUCTOR.into(),
        ctor_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    rt.set_global(realm, name_atom, ctor_val);
}

pub fn make_error(rt: &mut Runtime, realm: RealmId, kind: AtomId, message: &str) -> JsValue {
    let r = &rt.realms[realm.0 as usize];
    let proto = match kind {
        AtomId::TYPE_ERROR => r.type_error_proto,
        AtomId::REFERENCE_ERROR => r.reference_error_proto,
        AtomId::SYNTAX_ERROR => r.syntax_error_proto,
        AtomId::RANGE_ERROR => r.range_error_proto,
        AtomId::URI_ERROR => r.uri_error_proto,
        AtomId::EVAL_ERROR => r.eval_error_proto,
        _ => r.error_proto,
    };
    let obj = rt
        .heap
        .alloc_object_with_exotic(Some(proto), ExoticData::Error { name: kind });
    let saved = rt.push_root(JsValue::from_object(obj));
    let kind_name = rt.atoms.get(kind).to_string();
    let name_val = rt.alloc_string_value(&kind_name);
    rt.push_root(name_val);
    let msg_val = rt.alloc_string_value(message);
    rt.push_root(msg_val);
    let stack_str = rt.format_stack_trace(&kind_name, message);
    let stack_val = rt.alloc_string_value(&stack_str);
    rt.push_root(stack_val);
    rt.heap.set_own_property_with_flags(
        obj,
        AtomId::NAME.into(),
        name_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    rt.heap.set_own_property_with_flags(
        obj,
        AtomId::MESSAGE.into(),
        msg_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    rt.heap.set_own_property_with_flags(
        obj,
        AtomId::STACK.into(),
        stack_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    rt.pop_roots(saved);
    JsValue::from_object(obj)
}

fn ctor_error_impl(
    rt: &mut Runtime,
    realm: RealmId,
    kind: AtomId,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let msg = match args.first().copied() {
        None => String::new(),
        Some(v) if v.is_undefined() => String::new(),
        Some(v) => rt.format_value(v),
    };
    let err_val = make_error(rt, realm, kind, &msg);
    let root = rt.push_root(err_val);
    let result = attach_error_cause(rt, realm, err_val, args.get(1).copied());
    rt.pop_roots(root);
    result?;
    Ok(err_val)
}

fn attach_error_cause(
    rt: &mut Runtime,
    realm: RealmId,
    err_val: JsValue,
    options: Option<JsValue>,
) -> Result<(), VmError> {
    let Some(opts) = options else {
        return Ok(());
    };
    if opts.is_nullish() {
        return Ok(());
    }
    let Some(opts_obj) = opts.as_object() else {
        return Ok(());
    };
    let cause_atom = rt.atoms.intern("cause");
    if !rt.heap.has_property(opts_obj, cause_atom.into()) {
        return Ok(());
    }
    let Some(err_obj) = err_val.as_object() else {
        return Ok(());
    };
    let cause = rt.get_object_prop_with_getter(realm, opts_obj, cause_atom.into())?;
    let root = rt.push_root(cause);
    rt.heap.set_own_property_with_flags(
        err_obj,
        cause_atom.into(),
        cause,
        PropertyFlags::BUILTIN_METHOD,
    );
    rt.pop_roots(root);
    Ok(())
}

fn ctor_error(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    ctor_error_impl(rt, realm, AtomId::ERROR, args)
}

fn ctor_type_error(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    ctor_error_impl(rt, realm, AtomId::TYPE_ERROR, args)
}

fn ctor_reference_error(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    ctor_error_impl(rt, realm, AtomId::REFERENCE_ERROR, args)
}

fn ctor_syntax_error(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    ctor_error_impl(rt, realm, AtomId::SYNTAX_ERROR, args)
}

fn ctor_range_error(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    ctor_error_impl(rt, realm, AtomId::RANGE_ERROR, args)
}

fn ctor_uri_error(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    ctor_error_impl(rt, realm, AtomId::URI_ERROR, args)
}

fn ctor_eval_error(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    ctor_error_impl(rt, realm, AtomId::EVAL_ERROR, args)
}

pub fn make_aggregate_error(
    rt: &mut Runtime,
    realm: RealmId,
    errors: Vec<JsValue>,
    message: &str,
) -> JsValue {
    let agg_atom = rt.atoms.intern("AggregateError");
    let proto = rt.realms[realm.0 as usize].aggregate_error_proto;
    let root_start = rt.roots.len();
    for &e in &errors {
        rt.push_root(e);
    }
    let obj = rt
        .heap
        .alloc_object_with_exotic(Some(proto), ExoticData::Error { name: agg_atom });
    let obj_val = JsValue::from_object(obj);
    rt.push_root(obj_val);
    let err_arr = rt.heap.alloc_array(errors);
    let err_arr_val = JsValue::from_array(err_arr);
    rt.push_root(err_arr_val);
    let name_val = rt.alloc_string_value("AggregateError");
    rt.push_root(name_val);
    let msg_val = rt.alloc_string_value(message);
    rt.push_root(msg_val);
    let errors_atom = rt.atoms.intern("errors");
    rt.heap.set_own_property_with_flags(
        obj,
        AtomId::NAME.into(),
        name_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    rt.heap.set_own_property_with_flags(
        obj,
        AtomId::MESSAGE.into(),
        msg_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    rt.heap.set_own_property_with_flags(
        obj,
        errors_atom.into(),
        err_arr_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    rt.pop_roots(root_start);
    obj_val
}

fn ctor_aggregate_error(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let errors_arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let errors = rt.collect_iterable(realm, errors_arg)?;
    let msg = match args.get(1).copied() {
        None => String::new(),
        Some(v) if v.is_undefined() => String::new(),
        Some(v) => rt.format_value(v),
    };
    let agg_val = make_aggregate_error(rt, realm, errors, &msg);
    let root = rt.push_root(agg_val);
    let result = attach_error_cause(rt, realm, agg_val, args.get(2).copied());
    rt.pop_roots(root);
    result?;
    Ok(agg_val)
}

fn error_to_string(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(obj) = this.as_object() else {
        return Err(VmError::TypeError(
            "Error.prototype.toString requires object".into(),
        ));
    };
    let name = rt.heap.get_property(obj, AtomId::NAME);
    let msg = rt.heap.get_property(obj, AtomId::MESSAGE);
    let name_s = if name.is_undefined() {
        "Error".to_string()
    } else {
        rt.format_value(name)
    };
    let msg_s = if msg.is_undefined() {
        String::new()
    } else {
        rt.format_value(msg)
    };
    let out = if msg_s.is_empty() {
        name_s
    } else {
        format!("{name_s}: {msg_s}")
    };
    Ok(rt.alloc_string_value(&out))
}
