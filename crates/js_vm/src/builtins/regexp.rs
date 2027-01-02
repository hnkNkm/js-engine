use js_common::AtomId;

use crate::arena::{ObjectId, RealmId};
use crate::builtins::{define_method, define_method_atom};
use crate::embedder::VmError;
use crate::heap::{ExoticData, ObjectRecord};
use crate::regexp::{CompiledRegExp, RegExpExecError};
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let (obj_proto, re_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (r.object_proto, r.regexp_proto)
    };

    define_method_atom(rt, re_proto, AtomId::TEST, proto_test);
    define_method_atom(rt, re_proto, AtomId::EXEC, proto_exec);
    define_method_atom(rt, re_proto, AtomId::TO_STRING, proto_to_string);
    define_method(rt, re_proto, "compile", proto_compile);

    let ctor_id = rt.heap.register_native_ctor(AtomId::REGEXP, ctor_regexp);
    let ctor_val = JsValue::from_native_fn(ctor_id);
    let backing = rt.heap.ensure_native_backing_object(ctor_id, obj_proto);
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(re_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        re_proto,
        AtomId::CONSTRUCTOR.into(),
        ctor_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    rt.set_global(realm, AtomId::REGEXP, ctor_val);
}

pub fn alloc_regexp(
    rt: &mut Runtime,
    realm: RealmId,
    pattern: &str,
    flags: &str,
) -> Result<ObjectId, VmError> {
    let compiled = CompiledRegExp::compile(pattern, flags).map_err(VmError::SyntaxError)?;
    let proto = rt.realms[realm.0 as usize].regexp_proto;
    rt.gc_safepoint()?;
    let obj = rt
        .heap
        .alloc_object_with_exotic(Some(proto), ExoticData::RegExp(Box::new(compiled.clone())));
    write_regexp_properties(rt, obj, &compiled);
    Ok(obj)
}

fn write_regexp_properties(rt: &mut Runtime, obj_id: ObjectId, compiled: &CompiledRegExp) {
    let root = rt.push_root(JsValue::from_object(obj_id));
    let source_text = if compiled.pattern.is_empty() {
        "(?:)"
    } else {
        compiled.pattern.as_str()
    };
    let src_val = rt.alloc_string_value(source_text);
    rt.push_root(src_val);
    let flags_val = rt.alloc_string_value(&compiled.flags);
    rt.push_root(flags_val);
    rt.heap.set_own_property(obj_id, AtomId::SOURCE, src_val);
    rt.heap.set_own_property(obj_id, AtomId::FLAGS, flags_val);
    rt.heap
        .set_own_property(obj_id, AtomId::LAST_INDEX, JsValue::from_int32(0));
    let properties = [
        ("global", compiled.global),
        ("ignoreCase", compiled.ignore_case),
        ("multiline", compiled.multiline),
        ("dotAll", compiled.dot_all),
        ("sticky", compiled.sticky),
        ("unicode", compiled.unicode),
        ("unicodeSets", compiled.unicode_sets),
        ("hasIndices", compiled.has_indices),
    ];
    for (name, value) in properties {
        let atom = rt.atoms.intern(name);
        rt.heap
            .set_own_property(obj_id, atom, JsValue::from_bool(value));
    }
    rt.pop_roots(root);
}

pub fn get_compiled_regexp(rt: &Runtime, val: JsValue) -> Option<(ObjectId, CompiledRegExp)> {
    let obj_id = val.as_object()?;
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex == ObjectRecord::NO_EXOTIC {
        return None;
    }
    match rt.heap.exotics.get(ex) {
        ExoticData::RegExp(re) => Some((obj_id, (**re).clone())),
        _ => None,
    }
}

pub fn exec_compiled(
    rt: &mut Runtime,
    re: &CompiledRegExp,
    input: &str,
    start_u16: usize,
) -> Result<Option<crate::regexp::CaptureGroups>, VmError> {
    let mut tick = || rt.tick_work().is_err();
    match re.exec_with_tick(input, start_u16, &mut tick) {
        Ok(groups) => Ok(groups),
        Err(RegExpExecError::StepLimit) => Err(VmError::RangeError(
            "RegExp execution step limit exceeded".into(),
        )),
        Err(RegExpExecError::Interrupted) => Err(VmError::Interrupted),
    }
}

pub fn build_match_result(
    rt: &mut Runtime,
    input: &str,
    re: &CompiledRegExp,
    groups: &[Option<(usize, usize)>],
) -> JsValue {
    let root = rt.roots.len();
    let mut vals = Vec::with_capacity(groups.len());
    for g in groups {
        match g {
            Some((sb, eb)) => {
                let v = rt.alloc_string_value(&input[*sb..*eb]);
                rt.push_root(v);
                vals.push(v);
            }
            None => vals.push(JsValue::UNDEFINED),
        }
    }
    let arr_id = rt.heap.alloc_array(vals);
    let arr_val = JsValue::from_array(arr_id);
    rt.push_root(arr_val);
    let backing = rt.heap.ensure_array_backing_object(arr_id);
    let idx_u16 = groups[0].map_or(0, |(sb, _)| input[..sb].encode_utf16().count() as i32);
    let input_val = rt.alloc_string_value(input);
    rt.push_root(input_val);
    let index_atom = rt.atoms.intern("index");
    let input_atom = rt.atoms.intern("input");
    rt.heap
        .set_own_property(backing, index_atom, JsValue::from_int32(idx_u16));
    rt.heap.set_own_property(backing, input_atom, input_val);

    let groups_atom = rt.atoms.intern("groups");
    if re.has_named_groups() {
        let groups_obj = rt.heap.alloc_object(None);
        let groups_val = JsValue::from_object(groups_obj);
        rt.push_root(groups_val);
        for (name, group_idx) in re.named_groups() {
            let val = if let Some(Some((sb, eb))) = groups.get(*group_idx) {
                let v = rt.alloc_string_value(&input[*sb..*eb]);
                rt.push_root(v);
                v
            } else {
                JsValue::UNDEFINED
            };
            let atom = rt.atoms.intern(name);
            rt.heap.set_own_property(groups_obj, atom, val);
        }
        rt.heap.set_own_property(backing, groups_atom, groups_val);
    } else {
        rt.heap
            .set_own_property(backing, groups_atom, JsValue::UNDEFINED);
    }

    if re.has_indices {
        let mut pair_values = Vec::with_capacity(groups.len());
        for g in groups {
            match g {
                Some((sb, eb)) => {
                    let start = input[..*sb].encode_utf16().count() as i32;
                    let end = input[..*eb].encode_utf16().count() as i32;
                    let pair_id = rt
                        .heap
                        .alloc_array(vec![JsValue::from_int32(start), JsValue::from_int32(end)]);
                    pair_values.push(JsValue::from_array(pair_id));
                }
                None => pair_values.push(JsValue::UNDEFINED),
            }
        }
        let pair_snapshot = pair_values.clone();
        let indices_id = rt.heap.alloc_array(pair_values);
        let indices_val = JsValue::from_array(indices_id);
        rt.push_root(indices_val);
        let indices_backing = rt.heap.ensure_array_backing_object(indices_id);
        if re.has_named_groups() {
            let ig_obj = rt.heap.alloc_object(None);
            let ig_val = JsValue::from_object(ig_obj);
            rt.push_root(ig_val);
            for (name, group_idx) in re.named_groups() {
                let val = pair_snapshot
                    .get(*group_idx)
                    .copied()
                    .unwrap_or(JsValue::UNDEFINED);
                let atom = rt.atoms.intern(name);
                rt.heap.set_own_property(ig_obj, atom, val);
            }
            rt.heap
                .set_own_property(indices_backing, groups_atom, ig_val);
        } else {
            rt.heap
                .set_own_property(indices_backing, groups_atom, JsValue::UNDEFINED);
        }
        let indices_atom = rt.atoms.intern("indices");
        rt.heap.set_own_property(backing, indices_atom, indices_val);
    }
    rt.pop_roots(root);
    arr_val
}

fn to_regexp_string(rt: &mut Runtime, realm: RealmId, val: JsValue) -> Result<String, VmError> {
    if val.is_undefined() {
        return Ok(String::new());
    }
    let prim = if val.is_object() {
        rt.to_primitive(realm, val, "string")?
    } else {
        val
    };
    Ok(rt.format_value(prim))
}

fn regexp_source_and_flags(
    rt: &mut Runtime,
    realm: RealmId,
    pattern_arg: JsValue,
    flags_arg: JsValue,
) -> Result<(String, String), VmError> {
    if let Some((_, re)) = get_compiled_regexp(rt, pattern_arg) {
        let flags = if flags_arg.is_undefined() {
            re.flags
        } else {
            to_regexp_string(rt, realm, flags_arg)?
        };
        return Ok((re.pattern, flags));
    }
    let pattern = to_regexp_string(rt, realm, pattern_arg)?;
    let flags = to_regexp_string(rt, realm, flags_arg)?;
    Ok((pattern, flags))
}

fn ctor_regexp(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let pattern_arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let flags_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let (pattern, flags) = regexp_source_and_flags(rt, realm, pattern_arg, flags_arg)?;
    let obj = alloc_regexp(rt, realm, &pattern, &flags)?;
    Ok(JsValue::from_object(obj))
}

fn last_index_start(rt: &Runtime, obj_id: ObjectId) -> usize {
    let n = rt
        .heap
        .get_property(obj_id, AtomId::LAST_INDEX)
        .to_number_lossy();
    if n.is_nan() || n <= 0.0 {
        0
    } else {
        n as usize
    }
}

fn set_last_index(rt: &mut Runtime, obj_id: ObjectId, input: &str, end_byte: usize) {
    let end_u16 = input[..end_byte].encode_utf16().count() as i32;
    rt.heap
        .set_own_property(obj_id, AtomId::LAST_INDEX, JsValue::from_int32(end_u16));
}

fn proto_test(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some((obj_id, re)) = get_compiled_regexp(rt, this) else {
        return Err(VmError::TypeError(
            "RegExp.prototype.test called on non-RegExp".into(),
        ));
    };
    let input = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_default();
    let start = if re.global || re.sticky {
        last_index_start(rt, obj_id)
    } else {
        0
    };
    match exec_compiled(rt, &re, &input, start)? {
        Some(groups) => {
            if re.global || re.sticky {
                if let Some(Some((_, end_b))) = groups.first() {
                    set_last_index(rt, obj_id, &input, *end_b);
                }
            }
            Ok(JsValue::TRUE)
        }
        None => {
            if re.global || re.sticky {
                rt.heap
                    .set_own_property(obj_id, AtomId::LAST_INDEX, JsValue::from_int32(0));
            }
            Ok(JsValue::FALSE)
        }
    }
}

fn proto_exec(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some((obj_id, re)) = get_compiled_regexp(rt, this) else {
        return Err(VmError::TypeError(
            "RegExp.prototype.exec called on non-RegExp".into(),
        ));
    };
    let input = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_default();
    let start = if re.global || re.sticky {
        last_index_start(rt, obj_id)
    } else {
        0
    };
    match exec_compiled(rt, &re, &input, start)? {
        Some(groups) => {
            if re.global || re.sticky {
                if let Some(Some((_, end_b))) = groups.first() {
                    set_last_index(rt, obj_id, &input, *end_b);
                }
            }
            let root = rt.push_root(this);
            let arr_val = build_match_result(rt, &input, &re, &groups);
            rt.pop_roots(root);
            Ok(arr_val)
        }
        None => {
            if re.global || re.sticky {
                rt.heap
                    .set_own_property(obj_id, AtomId::LAST_INDEX, JsValue::from_int32(0));
            }
            Ok(JsValue::NULL)
        }
    }
}

fn proto_compile(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "RegExp.prototype.compile called on non-RegExp".into(),
        ));
    };
    if get_compiled_regexp(rt, this).is_none() {
        return Err(VmError::TypeError(
            "RegExp.prototype.compile called on non-RegExp".into(),
        ));
    }
    let pattern_arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let flags_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let (pattern, flags) = regexp_source_and_flags(rt, realm, pattern_arg, flags_arg)?;
    let compiled = CompiledRegExp::compile(&pattern, &flags).map_err(VmError::SyntaxError)?;
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex == ObjectRecord::NO_EXOTIC {
        return Err(VmError::TypeError(
            "RegExp.prototype.compile called on non-RegExp".into(),
        ));
    }
    write_regexp_properties(rt, obj_id, &compiled);
    match rt.heap.exotics.get_mut(ex) {
        ExoticData::RegExp(slot) => {
            **slot = compiled;
        }
        _ => {
            return Err(VmError::TypeError(
                "RegExp.prototype.compile called on non-RegExp".into(),
            ));
        }
    }
    Ok(this)
}

fn proto_to_string(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some((_, re)) = get_compiled_regexp(rt, this) else {
        return Err(VmError::TypeError(
            "RegExp.prototype.toString called on non-RegExp".into(),
        ));
    };
    let source = if re.pattern.is_empty() {
        "(?:)"
    } else {
        re.pattern.as_str()
    };
    let s = format!("/{}/{}", source, re.flags);
    Ok(rt.alloc_string_value(&s))
}
