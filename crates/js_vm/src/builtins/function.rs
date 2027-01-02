use js_common::AtomId;

use crate::arena::RealmId;
use crate::builtins::define_method;
use crate::embedder::VmError;
use crate::heap::NativeKind;
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let (obj_proto, fn_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (r.object_proto, r.function_proto)
    };

    define_method(rt, fn_proto, "call", proto_call);
    define_method(rt, fn_proto, "apply", proto_apply);
    define_method(rt, fn_proto, "bind", proto_bind);
    define_method(rt, fn_proto, "toString", proto_to_string);

    let ctor_id = rt
        .heap
        .register_native_ctor(AtomId::FUNCTION_CTOR, ctor_function);
    let ctor_val = JsValue::from_native_fn(ctor_id);
    let backing = rt.heap.ensure_native_backing_object(ctor_id, obj_proto);
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(fn_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        fn_proto,
        AtomId::CONSTRUCTOR.into(),
        ctor_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    rt.set_global(realm, AtomId::FUNCTION_CTOR, ctor_val);

    // Global eval()
    let eval_val = rt.define_global_fn(realm, "eval", global_eval);
    if let Some(id) = eval_val.as_native_fn() {
        rt.heap.mark_native_fn_is_eval(id);
    }
}

fn ctor_function(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (params, body) = if args.is_empty() {
        (String::new(), String::new())
    } else if args.len() == 1 {
        (String::new(), rt.format_value(args[0]))
    } else {
        let mut ps = Vec::with_capacity(args.len() - 1);
        for &p in &args[..args.len() - 1] {
            ps.push(rt.format_value(p));
        }
        (ps.join(","), rt.format_value(args[args.len() - 1]))
    };
    let src = format!("(function anonymous({params}\n) {{\n{body}\n}})");
    rt.eval_script(realm, &src, false)
}

fn global_eval(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(&first) = args.first() else {
        return Ok(JsValue::UNDEFINED);
    };
    if !first.is_string() {
        return Ok(first);
    }
    let src = rt.format_value(first);
    let inherited_strict = rt.current_strict();
    rt.eval_script_with_strict(realm, &src, false, inherited_strict)
}

fn proto_call(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if !rt.is_callable_value(this) {
        return Err(VmError::TypeError(
            "Function.prototype.call called on non-function".into(),
        ));
    }
    let this_arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let call_args = if args.len() > 1 { &args[1..] } else { &[] };
    rt.call_value(realm, this, this_arg, call_args)
}

fn proto_apply(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if !rt.is_callable_value(this) {
        return Err(VmError::TypeError(
            "Function.prototype.apply called on non-function".into(),
        ));
    }
    let this_arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let arg_array = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let call_args = if arg_array.is_nullish() {
        Vec::new()
    } else if let Some(arr_id) = arg_array.as_array() {
        rt.heap.arrays.get(arr_id.0).elements.clone()
    } else if let Some(obj_id) = arg_array.as_object() {
        let len = rt
            .heap
            .get_property(obj_id, AtomId::LENGTH)
            .to_number_lossy()
            .max(0.0) as usize;
        let mut list = Vec::with_capacity(len);
        for i in 0..len {
            let key = rt.intern(&i.to_string());
            let v = rt.get_object_prop_with_getter(realm, obj_id, key.into())?;
            list.push(v);
        }
        list
    } else {
        return Err(VmError::TypeError(
            "CreateListFromArrayLike called on non-object".into(),
        ));
    };
    rt.call_value(realm, this, this_arg, &call_args)
}

fn proto_bind(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    rt.gc_safepoint()?;
    if !rt.is_callable_value(this) {
        return Err(VmError::TypeError(
            "Function.prototype.bind called on non-function".into(),
        ));
    }
    let bound_this = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let bound_args = if args.len() > 1 {
        args[1..].to_vec()
    } else {
        Vec::new()
    };
    let target_length = rt
        .get_value_prop_with_getter_key(realm, this, AtomId::LENGTH.into())
        .map(|v| {
            let n = v.to_number_lossy();
            if n.is_finite() && n > 0.0 {
                n.trunc().min(255.0) as u8
            } else {
                0
            }
        })
        .unwrap_or(0);
    let bound_length = target_length.saturating_sub(bound_args.len().min(255) as u8);
    let (target_name, is_ctor) = if let Some(fid) = this.as_function() {
        let func = rt.heap.functions.get(fid.0);
        let name_atom = func
            .name_override
            .or(rt.heap.protos[func.proto_id as usize].name);
        let base = name_atom
            .map(|a| rt.atoms.get(a).to_string())
            .unwrap_or_default();
        (
            format!("bound {base}"),
            rt.heap.functions.get(fid.0).is_constructor,
        )
    } else if let Some(nf) = this.as_native_fn() {
        match rt.heap.native_fn(nf) {
            Some(entry) => (
                format!("bound {}", rt.atoms.get(entry.name)),
                entry.is_constructor,
            ),
            None => ("bound".into(), false),
        }
    } else if let Some(host_id) = this.as_host_object() {
        let (name, ctor) = {
            let host = rt.heap.host_objects.get(host_id.0).borrow();
            (format!("bound {}", host.type_name()), host.is_constructor())
        };
        (name, ctor)
    } else {
        ("bound".into(), false)
    };
    let name_atom = rt.intern(&target_name);
    let id = rt.heap.register_native_kind_with_ctor(
        name_atom,
        NativeKind::Bound {
            target: this,
            bound_this,
            bound_args,
        },
        is_ctor,
    );
    if let Some(entry) = rt.heap.native_fn_mut(id) {
        entry.length = bound_length;
    }
    Ok(JsValue::from_native_fn(id))
}

fn proto_to_string(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    if let Some(fid) = this.as_function() {
        let pid = rt.heap.functions.get(fid.0).proto_id;
        let proto = &rt.heap.protos[pid as usize];
        let name = proto.name.map(|a| rt.atoms.get(a)).unwrap_or("");
        let text = if proto.is_class_constructor {
            format!("class {name} {{ [bytecode] }}")
        } else if proto.is_async && proto.is_generator {
            format!("async function* {name}() {{ [bytecode] }}")
        } else if proto.is_async {
            format!("async function {name}() {{ [bytecode] }}")
        } else if proto.is_generator {
            format!("function* {name}() {{ [bytecode] }}")
        } else {
            format!("function {name}() {{ [bytecode] }}")
        };
        return Ok(rt.alloc_string_value(&text));
    }
    if let Some(nf) = this.as_native_fn() {
        let Some(entry) = rt.heap.native_fn(nf) else {
            return Err(VmError::TypeError(
                "Function.prototype.toString requires a function".into(),
            ));
        };
        let name = rt.atoms.get(entry.name).to_string();
        return Ok(rt.alloc_string_value(&format!("function {name}() {{ [native code] }}")));
    }
    if let Some(host_id) = this.as_host_object() {
        let name = {
            let host = rt.heap.host_objects.get(host_id.0).borrow();
            if host.is_callable() {
                Some(host.type_name().to_string())
            } else {
                None
            }
        };
        if let Some(name) = name {
            return Ok(rt.alloc_string_value(&format!("function {name}() {{ [native code] }}")));
        }
    }
    Err(VmError::TypeError(
        "Function.prototype.toString requires a function".into(),
    ))
}
