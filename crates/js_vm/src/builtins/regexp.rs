use js_common::AtomId;

use crate::arena::{ObjectId, RealmId};
use crate::builtins::define_method_atom;
use crate::embedder::VmError;
use crate::heap::{ExoticData, ObjectRecord};
use crate::regexp::CompiledRegExp;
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
    let global = compiled.global;
    let ignore_case = compiled.ignore_case;
    let multiline = compiled.multiline;
    let obj = rt
        .heap
        .alloc_object_with_exotic(Some(proto), ExoticData::RegExp(Box::new(compiled)));
    let root_mark = rt.push_root(JsValue::from_object(obj));
    let src_val = rt.alloc_string_value(pattern);
    let flg_val = rt.alloc_string_value(flags);
    rt.heap.set_own_property(obj, AtomId::SOURCE, src_val);
    rt.heap.set_own_property(obj, AtomId::FLAGS, flg_val);
    rt.heap
        .set_own_property(obj, AtomId::LAST_INDEX, JsValue::from_int32(0));
    let g_atom = rt.atoms.intern("global");
    let i_atom = rt.atoms.intern("ignoreCase");
    let m_atom = rt.atoms.intern("multiline");
    rt.heap
        .set_own_property(obj, g_atom, JsValue::from_bool(global));
    rt.heap
        .set_own_property(obj, i_atom, JsValue::from_bool(ignore_case));
    rt.heap
        .set_own_property(obj, m_atom, JsValue::from_bool(multiline));
    rt.pop_roots(root_mark);
    Ok(obj)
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

fn ctor_regexp(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let pat = args
        .first()
        .filter(|v| !v.is_undefined())
        .map(|&v| rt.format_value(v))
        .unwrap_or_default();
    let flags = args
        .get(1)
        .filter(|v| !v.is_undefined())
        .map(|&v| rt.format_value(v))
        .unwrap_or_default();
    let obj = alloc_regexp(rt, realm, &pat, &flags)?;
    Ok(JsValue::from_object(obj))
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
        rt.heap
            .get_property(obj_id, AtomId::LAST_INDEX)
            .to_number_lossy()
            .max(0.0) as usize
    } else {
        0
    };
    match re.exec(&input, start) {
        Some(groups) => {
            if re.global || re.sticky {
                if let Some(Some((_, end_b))) = groups.first() {
                    let end_u16 = input[..*end_b].encode_utf16().count();
                    rt.heap.set_own_property(
                        obj_id,
                        AtomId::LAST_INDEX,
                        JsValue::from_int32(end_u16 as i32),
                    );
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
        rt.heap
            .get_property(obj_id, AtomId::LAST_INDEX)
            .to_number_lossy()
            .max(0.0) as usize
    } else {
        0
    };
    match re.exec(&input, start) {
        Some(groups) => {
            let root = rt.push_root(this);
            let mut vals = Vec::with_capacity(groups.len());
            for g in &groups {
                match g {
                    Some((sb, eb)) => {
                        let v = rt.alloc_string_value(&input[*sb..*eb]);
                        rt.push_root(v);
                        vals.push(v);
                    }
                    None => vals.push(JsValue::UNDEFINED),
                }
            }
            if re.global || re.sticky {
                if let Some(Some((_, end_b))) = groups.first() {
                    let end_u16 = input[..*end_b].encode_utf16().count();
                    rt.heap.set_own_property(
                        obj_id,
                        AtomId::LAST_INDEX,
                        JsValue::from_int32(end_u16 as i32),
                    );
                }
            }
            let arr_id = rt.heap.alloc_array(vals);
            let arr_val = JsValue::from_array(arr_id);
            rt.push_root(arr_val);
            let idx_u16 = groups[0]
                .map(|(sb, _)| input[..sb].encode_utf16().count() as i32)
                .unwrap_or(0);
            let input_val = rt.alloc_string_value(&input);
            let backing = rt.heap.ensure_array_backing_object(arr_id);
            let idx_atom = rt.atoms.intern("index");
            let input_atom = rt.atoms.intern("input");
            rt.heap
                .set_own_property(backing, idx_atom, JsValue::from_int32(idx_u16));
            rt.heap.set_own_property(backing, input_atom, input_val);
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
    let s = format!("/{}/{}", re.pattern, re.flags);
    Ok(rt.alloc_string_value(&s))
}
