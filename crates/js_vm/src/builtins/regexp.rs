use js_common::AtomId;

use crate::arena::{ObjectId, RealmId, SymbolId};
use crate::builtins::{define_method, define_method_atom};
use crate::embedder::VmError;
use crate::heap::{ExoticData, NativeFn, ObjectRecord};
use crate::regexp::{CompiledRegExp, RegExpExecError};
use crate::shape::{PropKey, PropertyFlags};
use crate::string::{alloc_js_string_utf16, js_string_utf16};
use crate::value::JsValue;
use crate::vm::Runtime;

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let (obj_proto, re_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (r.object_proto, r.regexp_proto)
    };

    super::symbol::ensure_well_known_symbols(rt);
    define_method_atom(rt, re_proto, AtomId::TEST, proto_test);
    define_method_atom(rt, re_proto, AtomId::EXEC, proto_exec);
    define_method_atom(rt, re_proto, AtomId::TO_STRING, proto_to_string);
    define_method(rt, re_proto, "compile", proto_compile);
    define_symbol_method(
        rt,
        re_proto,
        SymbolId::MATCH,
        AtomId::MATCH,
        proto_symbol_match,
    );
    define_symbol_method(
        rt,
        re_proto,
        SymbolId::REPLACE,
        AtomId::REPLACE,
        proto_symbol_replace,
    );
    define_symbol_method(
        rt,
        re_proto,
        SymbolId::SEARCH,
        AtomId::SEARCH,
        proto_symbol_search,
    );
    define_symbol_method(
        rt,
        re_proto,
        SymbolId::SPLIT,
        AtomId::SPLIT,
        proto_symbol_split,
    );
    define_symbol_method(
        rt,
        re_proto,
        SymbolId::MATCH_ALL,
        AtomId::MATCH_ALL,
        proto_symbol_match_all,
    );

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
    let species_getter = rt.heap.register_native_fn(AtomId::SPECIES, species_getter);
    rt.heap.define_accessor_with_flags(
        backing,
        PropKey::Symbol(SymbolId::SPECIES),
        Some(JsValue::from_native_fn(species_getter)),
        None,
        PropertyFlags(PropertyFlags::CONFIGURABLE | PropertyFlags::ACCESSOR),
    );
    rt.set_global(realm, AtomId::REGEXP, ctor_val);
}

fn species_getter(
    _rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(this)
}

fn regexp_species_constructor(
    rt: &mut Runtime,
    realm: RealmId,
    obj: JsValue,
    default_ctor: JsValue,
) -> Result<JsValue, VmError> {
    let ctor = rt.get_value_prop_with_getter_key(realm, obj, AtomId::CONSTRUCTOR.into())?;
    if ctor.is_undefined() {
        return Ok(default_ctor);
    }
    if !(ctor.is_object()
        || ctor.is_array()
        || ctor.is_function()
        || ctor.as_host_object().is_some())
    {
        return Err(VmError::TypeError(
            "RegExp constructor property is not an object".into(),
        ));
    }
    let root = rt.push_root(ctor);
    let out = (|| -> Result<JsValue, VmError> {
        let species =
            rt.get_value_prop_with_getter_key(realm, ctor, PropKey::Symbol(SymbolId::SPECIES))?;
        if species.is_nullish() {
            return Ok(default_ctor);
        }
        if rt.is_constructor_value(species) {
            return Ok(species);
        }
        Err(VmError::TypeError(
            "RegExp species is not a constructor".into(),
        ))
    })();
    rt.pop_roots(root);
    out
}

fn define_symbol_method(
    rt: &mut Runtime,
    obj: ObjectId,
    symbol: SymbolId,
    name: AtomId,
    func: NativeFn,
) {
    let nf = rt.heap.register_native_fn(name, func);
    rt.heap.set_own_property_with_flags(
        obj,
        symbol.into(),
        JsValue::from_native_fn(nf),
        PropertyFlags::BUILTIN_METHOD,
    );
}

pub fn alloc_regexp(
    rt: &mut Runtime,
    realm: RealmId,
    pattern: &str,
    flags: &str,
) -> Result<ObjectId, VmError> {
    alloc_regexp_impl(rt, realm, pattern, flags, None)
}

pub fn alloc_regexp_with_source(
    rt: &mut Runtime,
    realm: RealmId,
    pattern: &str,
    flags: &str,
    source_units: &[u16],
) -> Result<ObjectId, VmError> {
    alloc_regexp_impl(rt, realm, pattern, flags, Some(source_units))
}

fn alloc_regexp_impl(
    rt: &mut Runtime,
    realm: RealmId,
    pattern: &str,
    flags: &str,
    source_units: Option<&[u16]>,
) -> Result<ObjectId, VmError> {
    let mut compiled = CompiledRegExp::compile(pattern, flags).map_err(VmError::SyntaxError)?;
    if let Some(units) = source_units {
        compiled.source_units = units.to_vec();
    }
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
    let source_units = crate::regexp::escape_regexp_source(&compiled.source_units);
    let src_val = alloc_js_string_utf16(rt, &source_units);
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
    input: &[u16],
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
    input: &[u16],
    re: &CompiledRegExp,
    groups: &[Option<(usize, usize)>],
) -> JsValue {
    let root = rt.roots.len();
    let mut vals = Vec::with_capacity(groups.len());
    for g in groups {
        match g {
            Some((sb, eb)) => {
                let v = alloc_js_string_utf16(rt, &input[*sb..*eb]);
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
    let idx_u16 = groups[0].map_or(0, |(sb, _)| sb as i32);
    let input_val = alloc_js_string_utf16(rt, input);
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
                let v = alloc_js_string_utf16(rt, &input[*sb..*eb]);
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
                    let start = *sb as i32;
                    let end = *eb as i32;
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

fn to_regexp_pattern(
    rt: &mut Runtime,
    realm: RealmId,
    val: JsValue,
) -> Result<(String, Vec<u16>), VmError> {
    if val.is_undefined() {
        return Ok((String::new(), Vec::new()));
    }
    let prim = if val.is_object() {
        rt.to_primitive(realm, val, "string")?
    } else {
        val
    };
    let units = if prim.is_string() {
        js_string_utf16(rt, prim).unwrap_or_default()
    } else {
        rt.format_value(prim).encode_utf16().collect()
    };
    Ok((crate::regexp::escape_lone_surrogates(&units), units))
}

fn regexp_source_and_flags(
    rt: &mut Runtime,
    realm: RealmId,
    pattern_arg: JsValue,
    flags_arg: JsValue,
) -> Result<(String, String, Vec<u16>), VmError> {
    if let Some((_, re)) = get_compiled_regexp(rt, pattern_arg) {
        let flags = if flags_arg.is_undefined() {
            re.flags
        } else {
            to_regexp_string(rt, realm, flags_arg)?
        };
        return Ok((re.pattern, flags, re.source_units));
    }
    let (pattern, source_units) = to_regexp_pattern(rt, realm, pattern_arg)?;
    let flags = to_regexp_string(rt, realm, flags_arg)?;
    Ok((pattern, flags, source_units))
}

fn ctor_regexp(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let pattern_arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let flags_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let (pattern, flags, source_units) =
        regexp_source_and_flags(rt, realm, pattern_arg, flags_arg)?;
    let obj = alloc_regexp_with_source(rt, realm, &pattern, &flags, &source_units)?;
    Ok(JsValue::from_object(obj))
}

fn last_index_start(rt: &Runtime, obj_id: ObjectId) -> usize {
    let value = rt.heap.get_property(obj_id, AtomId::LAST_INDEX);
    let n = crate::builtins::number_math::to_number_strict(rt, value);
    if n.is_nan() || n <= 0.0 {
        0
    } else if n.is_infinite() {
        usize::MAX
    } else {
        n.trunc() as usize
    }
}

fn set_last_index(rt: &mut Runtime, obj_id: ObjectId, end_u16: usize) {
    rt.heap.set_own_property(
        obj_id,
        AtomId::LAST_INDEX,
        JsValue::from_int32(end_u16 as i32),
    );
}

fn proto_test(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some((obj_id, re)) = get_compiled_regexp(rt, this) else {
        return Err(VmError::TypeError(
            "RegExp.prototype.test called on non-RegExp".into(),
        ));
    };
    let input = match args.first() {
        Some(&v) => to_string_units(rt, realm, v)?,
        None => Vec::new(),
    };
    let start = if re.global || re.sticky {
        last_index_start(rt, obj_id)
    } else {
        0
    };
    match exec_compiled(rt, &re, &input, start)? {
        Some(groups) => {
            if re.global || re.sticky {
                if let Some(Some((_, end_b))) = groups.first() {
                    set_last_index(rt, obj_id, *end_b);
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
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some((obj_id, re)) = get_compiled_regexp(rt, this) else {
        return Err(VmError::TypeError(
            "RegExp.prototype.exec called on non-RegExp".into(),
        ));
    };
    let input = match args.first() {
        Some(&v) => to_string_units(rt, realm, v)?,
        None => Vec::new(),
    };
    let start = if re.global || re.sticky {
        last_index_start(rt, obj_id)
    } else {
        0
    };
    match exec_compiled(rt, &re, &input, start)? {
        Some(groups) => {
            if re.global || re.sticky {
                if let Some(Some((_, end_b))) = groups.first() {
                    set_last_index(rt, obj_id, *end_b);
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

pub(crate) fn to_string_value(
    rt: &mut Runtime,
    realm: RealmId,
    val: JsValue,
) -> Result<JsValue, VmError> {
    if val.is_string() {
        return Ok(val);
    }
    let prim = if val.is_object() || val.is_array() || val.is_function() {
        rt.to_primitive(realm, val, "string")?
    } else {
        val
    };
    if prim.is_string() {
        Ok(prim)
    } else {
        let s = rt.format_value(prim);
        Ok(rt.alloc_string_value(&s))
    }
}

fn to_string_units(rt: &mut Runtime, realm: RealmId, val: JsValue) -> Result<Vec<u16>, VmError> {
    let s = to_string_value(rt, realm, val)?;
    Ok(value_string_units(rt, s))
}

fn value_string_units(rt: &Runtime, val: JsValue) -> Vec<u16> {
    js_string_utf16(rt, val).unwrap_or_else(|| rt.format_value(val).encode_utf16().collect())
}

fn to_number_value(rt: &mut Runtime, realm: RealmId, val: JsValue) -> Result<f64, VmError> {
    let prim = if val.is_object() || val.is_array() || val.is_function() {
        rt.to_primitive(realm, val, "number")?
    } else {
        val
    };
    Ok(crate::builtins::number_math::to_number_strict(rt, prim))
}

fn to_length_usize(rt: &mut Runtime, realm: RealmId, val: JsValue) -> Result<usize, VmError> {
    let n = to_number_value(rt, realm, val)?;
    if n.is_nan() || n <= 0.0 {
        Ok(0)
    } else if n.is_infinite() {
        Ok(usize::MAX / 2)
    } else {
        Ok(n.trunc() as usize)
    }
}

fn split_limit_value(rt: &mut Runtime, realm: RealmId, args: &[JsValue]) -> Result<usize, VmError> {
    match args.get(1) {
        None => Ok(usize::MAX),
        Some(v) if v.is_undefined() => Ok(usize::MAX),
        Some(&v) => {
            let n = to_number_value(rt, realm, v)?;
            if !n.is_finite() || n == 0.0 {
                Ok(0)
            } else {
                Ok(n.trunc().rem_euclid(4_294_967_296.0) as usize)
            }
        }
    }
}

fn get_bool_prop(
    rt: &mut Runtime,
    realm: RealmId,
    obj_id: ObjectId,
    name: &str,
) -> Result<bool, VmError> {
    let v = rt.get_object_prop_str(realm, obj_id, name)?;
    Ok(rt.is_truthy(v))
}

fn get_last_index_num(rt: &mut Runtime, realm: RealmId, obj_id: ObjectId) -> Result<f64, VmError> {
    let v = rt.get_object_prop_str(realm, obj_id, "lastIndex")?;
    let n = to_number_value(rt, realm, v)?;
    Ok(if n.is_nan() { 0.0 } else { n.trunc() })
}

fn set_last_index_num(
    rt: &mut Runtime,
    realm: RealmId,
    obj_id: ObjectId,
    value: f64,
) -> Result<(), VmError> {
    rt.set_object_prop_with_setter(
        realm,
        obj_id,
        AtomId::LAST_INDEX.into(),
        JsValue::from_number(value),
    )
}

fn result_backing(rt: &mut Runtime, val: JsValue) -> Option<ObjectId> {
    if let Some(obj) = val.as_object() {
        Some(obj)
    } else {
        val.as_array()
            .map(|arr| rt.heap.ensure_array_backing_object(arr))
    }
}

fn get_result_prop(
    rt: &mut Runtime,
    realm: RealmId,
    result: JsValue,
    key: &str,
) -> Result<JsValue, VmError> {
    let Some(obj) = result_backing(rt, result) else {
        return Ok(JsValue::UNDEFINED);
    };
    let atom = rt.atoms.intern(key);
    rt.get_object_prop_with_getter(realm, obj, atom.into())
}

fn exec_result_values(
    rt: &mut Runtime,
    realm: RealmId,
    result: JsValue,
) -> Result<Vec<JsValue>, VmError> {
    if let Some(vals) = rt.read_array_values(result) {
        return Ok(vals);
    }
    let Some(obj) = result.as_object() else {
        return Err(VmError::TypeError(
            "RegExp exec result is not an object".into(),
        ));
    };
    let len_val = rt.get_object_prop_str(realm, obj, "length")?;
    let len = to_length_usize(rt, realm, len_val)?;
    let mut vals = Vec::new();
    for i in 0..len.min(1_000_000) {
        let key = i.to_string();
        vals.push(rt.get_object_prop_str(realm, obj, &key)?);
    }
    Ok(vals)
}

fn call_regexp_exec(
    rt: &mut Runtime,
    realm: RealmId,
    rx: JsValue,
    input: JsValue,
) -> Result<JsValue, VmError> {
    let Some(obj_id) = rx.as_object() else {
        return Err(VmError::TypeError(
            "RegExp method called on non-object".into(),
        ));
    };
    let exec = rt.get_object_prop_with_getter(realm, obj_id, AtomId::EXEC.into())?;
    if !exec.is_function() {
        return Err(VmError::TypeError("RegExp exec is not a function".into()));
    }
    rt.call_value(realm, exec, rx, &[input])
}

fn advance_string_index(units: &[u16], index: usize, unicode: bool) -> usize {
    if !unicode {
        return index.saturating_add(1);
    }
    if index + 1 >= units.len() {
        return index.saturating_add(1);
    }
    let first = units[index];
    if (0xD800..=0xDBFF).contains(&first) {
        let second = units[index + 1];
        if (0xDC00..=0xDFFF).contains(&second) {
            return index + 2;
        }
    }
    index + 1
}

fn exec_match_units(
    rt: &mut Runtime,
    realm: RealmId,
    result: JsValue,
) -> Result<Vec<u16>, VmError> {
    let root = rt.roots.len();
    rt.push_root(result);
    let out = (|| -> Result<Vec<u16>, VmError> {
        let vals = exec_result_values(rt, realm, result)?;
        let matched = vals.first().copied().unwrap_or(JsValue::UNDEFINED);
        to_string_units(rt, realm, matched)
    })();
    rt.pop_roots(root);
    out
}

#[allow(clippy::too_many_arguments)]
fn get_substitution_units(
    rt: &mut Runtime,
    realm: RealmId,
    matched: &[u16],
    s_units: &[u16],
    position: usize,
    captures: &[Option<Vec<u16>>],
    named_captures: JsValue,
    template: &[u16],
) -> Result<Vec<u16>, VmError> {
    let mut out = Vec::with_capacity(template.len());
    let mut i = 0usize;
    let mut work = 0usize;
    let match_end = position.saturating_add(matched.len()).min(s_units.len());
    let position = position.min(s_units.len());
    while i < template.len() {
        rt.work_step(&mut work)?;
        if template[i] == b'$' as u16 && i + 1 < template.len() {
            match template[i + 1] {
                0x24 => {
                    out.push(0x24);
                    i += 2;
                    continue;
                }
                0x26 => {
                    out.extend_from_slice(matched);
                    i += 2;
                    continue;
                }
                0x60 => {
                    out.extend_from_slice(&s_units[..position]);
                    i += 2;
                    continue;
                }
                0x27 => {
                    out.extend_from_slice(&s_units[match_end..]);
                    i += 2;
                    continue;
                }
                0x3C => {
                    let mut end = i + 2;
                    while end < template.len() && template[end] != b'>' as u16 {
                        end += 1;
                    }
                    if end < template.len() {
                        let name_units = &template[i + 2..end];
                        if let Some(groups_obj) = named_captures.as_object() {
                            let name = String::from_utf16_lossy(name_units);
                            let atom = rt.atoms.intern(&name);
                            let val =
                                rt.get_object_prop_with_getter(realm, groups_obj, atom.into())?;
                            if !val.is_undefined() {
                                let units = to_string_units(rt, realm, val)?;
                                out.extend_from_slice(&units);
                            }
                            i = end + 1;
                            continue;
                        }
                        out.extend_from_slice(&template[i..=end]);
                        i = end + 1;
                        continue;
                    }
                }
                0x30..=0x39 => {
                    let d1 = (template[i + 1] - 0x30) as usize;
                    let mut gidx = d1;
                    let mut consumed = 2usize;
                    if i + 2 < template.len() {
                        let b2 = template[i + 2];
                        if (0x30..=0x39).contains(&b2) {
                            let two = d1 * 10 + (b2 - 0x30) as usize;
                            if two > 0 && two <= captures.len() {
                                gidx = two;
                                consumed = 3;
                            }
                        }
                    }
                    if gidx > 0 && gidx <= captures.len() {
                        if let Some(Some(units)) = captures.get(gidx - 1) {
                            out.extend_from_slice(units);
                        }
                        i += consumed;
                        continue;
                    }
                }
                _ => {}
            }
        }
        out.push(template[i]);
        i += 1;
    }
    Ok(out)
}

pub(crate) fn get_symbol_method(
    rt: &mut Runtime,
    realm: RealmId,
    val: JsValue,
    symbol: SymbolId,
) -> Result<Option<JsValue>, VmError> {
    let Some(obj_id) = val.as_object() else {
        return Ok(None);
    };
    let method = rt.get_object_prop_with_getter(realm, obj_id, symbol.into())?;
    if method.is_undefined() {
        Ok(None)
    } else if method.is_function() {
        Ok(Some(method))
    } else {
        Err(VmError::TypeError("Symbol method is not a function".into()))
    }
}

pub(crate) fn is_regexp(rt: &mut Runtime, realm: RealmId, val: JsValue) -> Result<bool, VmError> {
    let Some(obj_id) = val.as_object() else {
        return Ok(false);
    };
    let m = rt.get_object_prop_with_getter(realm, obj_id, SymbolId::MATCH.into())?;
    Ok(!m.is_undefined() && rt.is_truthy(m))
}

pub(crate) fn flags_contains_g(
    rt: &mut Runtime,
    realm: RealmId,
    val: JsValue,
) -> Result<bool, VmError> {
    let Some(obj_id) = val.as_object() else {
        return Ok(false);
    };
    let flags = rt.get_object_prop_str(realm, obj_id, "flags")?;
    let units = to_string_units(rt, realm, flags)?;
    Ok(units.contains(&(b'g' as u16)))
}

fn proto_symbol_match(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "RegExp.prototype[Symbol.match] called on non-object".into(),
        ));
    };
    let input_arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let input_val = to_string_value(rt, realm, input_arg)?;
    let input_units = value_string_units(rt, input_val);
    let global = get_bool_prop(rt, realm, obj_id, "global")?;
    if !global {
        return call_regexp_exec(rt, realm, this, input_val);
    }
    let unicode = get_bool_prop(rt, realm, obj_id, "unicode")?
        || get_bool_prop(rt, realm, obj_id, "unicodeSets")?;
    set_last_index_num(rt, realm, obj_id, 0.0)?;
    let root = rt.roots.len();
    rt.push_root(input_val);
    let out = (|| -> Result<JsValue, VmError> {
        let mut matches: Vec<JsValue> = Vec::new();
        loop {
            let result = call_regexp_exec(rt, realm, this, input_val)?;
            if result.is_null() {
                break;
            }
            let vals = exec_result_values(rt, realm, result)?;
            let matched = vals.first().copied().unwrap_or(JsValue::UNDEFINED);
            let matched_val = if matched.is_string() {
                matched
            } else {
                to_string_value(rt, realm, matched)?
            };
            let matched_units = value_string_units(rt, matched_val);
            rt.push_root(matched_val);
            matches.push(matched_val);
            if matched_units.is_empty() {
                let li = get_last_index_num(rt, realm, obj_id)?;
                let idx = if li.is_infinite() {
                    input_units.len()
                } else if li <= 0.0 {
                    0
                } else {
                    (li as usize).min(input_units.len())
                };
                let next = advance_string_index(&input_units, idx, unicode);
                set_last_index_num(rt, realm, obj_id, next as f64)?;
            }
        }
        if matches.is_empty() {
            Ok(JsValue::NULL)
        } else {
            Ok(JsValue::from_array(rt.heap.alloc_array(matches)))
        }
    })();
    rt.pop_roots(root);
    out
}

fn proto_symbol_search(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "RegExp.prototype[Symbol.search] called on non-object".into(),
        ));
    };
    let input_arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let input_val = to_string_value(rt, realm, input_arg)?;
    let previous = rt.get_object_prop_str(realm, obj_id, "lastIndex")?;
    set_last_index_num(rt, realm, obj_id, 0.0)?;
    let root = rt.roots.len();
    rt.push_root(input_val);
    rt.push_root(previous);
    let out = (|| -> Result<JsValue, VmError> {
        let result = call_regexp_exec(rt, realm, this, input_val)?;
        if result.is_null() {
            return Ok(JsValue::from_int32(-1));
        }
        let index = get_result_prop(rt, realm, result, "index")?;
        let n = to_number_value(rt, realm, index)?;
        let idx = if n.is_nan() || n <= 0.0 {
            0
        } else if n.is_infinite() {
            i32::MAX
        } else {
            n.trunc() as i32
        };
        Ok(JsValue::from_int32(idx))
    })();
    let restore =
        rt.set_object_prop_with_setter(realm, obj_id, AtomId::LAST_INDEX.into(), previous);
    rt.pop_roots(root);
    let value = out?;
    restore?;
    Ok(value)
}

fn proto_symbol_replace(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "RegExp.prototype[Symbol.replace] called on non-object".into(),
        ));
    };
    let input_arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let replace_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let s_val = to_string_value(rt, realm, input_arg)?;
    let s_units = value_string_units(rt, s_val);
    let functional = replace_val.is_function();
    let template_units = if functional {
        Vec::new()
    } else {
        to_string_units(rt, realm, replace_val)?
    };
    let global = get_bool_prop(rt, realm, obj_id, "global")?;
    let unicode = get_bool_prop(rt, realm, obj_id, "unicode")?
        || get_bool_prop(rt, realm, obj_id, "unicodeSets")?;
    let root = rt.roots.len();
    rt.push_root(s_val);
    rt.push_root(replace_val);
    let out = (|| -> Result<JsValue, VmError> {
        if global {
            set_last_index_num(rt, realm, obj_id, 0.0)?;
        }
        let mut results: Vec<JsValue> = Vec::new();
        if !global {
            let result = call_regexp_exec(rt, realm, this, s_val)?;
            if result.is_null() {
                return Ok(s_val);
            }
            rt.push_root(result);
            results.push(result);
        } else {
            loop {
                let result = call_regexp_exec(rt, realm, this, s_val)?;
                if result.is_null() {
                    break;
                }
                rt.push_root(result);
                let m0 = exec_match_units(rt, realm, result)?;
                results.push(result);
                if m0.is_empty() {
                    let li = get_last_index_num(rt, realm, obj_id)?;
                    let idx = if li.is_infinite() {
                        s_units.len()
                    } else if li <= 0.0 {
                        0
                    } else {
                        (li as usize).min(s_units.len())
                    };
                    let next = advance_string_index(&s_units, idx, unicode);
                    set_last_index_num(rt, realm, obj_id, next as f64)?;
                }
            }
        }
        let mut out: Vec<u16> = Vec::new();
        let mut next_source_position = 0usize;
        for result in results {
            let vals = exec_result_values(rt, realm, result)?;
            let matched_val = vals.first().copied().unwrap_or(JsValue::UNDEFINED);
            let matched_units = to_string_units(rt, realm, matched_val)?;
            let index_val = get_result_prop(rt, realm, result, "index")?;
            let pos_num = to_length_usize(rt, realm, index_val)?;
            let position = pos_num.min(s_units.len());
            let mut mut_captures: Vec<Option<Vec<u16>>> =
                Vec::with_capacity(vals.len().saturating_sub(1));
            for cap in vals.iter().skip(1) {
                if cap.is_undefined() {
                    mut_captures.push(None);
                } else {
                    mut_captures.push(Some(to_string_units(rt, realm, *cap)?));
                }
            }
            let groups_val = get_result_prop(rt, realm, result, "groups")?;
            let replacement = if functional {
                let arg_root = rt.roots.len();
                let matched_arg = if matched_val.is_string() {
                    matched_val
                } else {
                    alloc_js_string_utf16(rt, &matched_units)
                };
                rt.push_root(matched_arg);
                let mut call_args = Vec::with_capacity(mut_captures.len() + 3);
                call_args.push(matched_arg);
                for cap in &mut_captures {
                    match cap {
                        Some(units) => {
                            let v = alloc_js_string_utf16(rt, units);
                            rt.push_root(v);
                            call_args.push(v);
                        }
                        None => call_args.push(JsValue::UNDEFINED),
                    }
                }
                call_args.push(JsValue::from_int32(position as i32));
                call_args.push(s_val);
                if !groups_val.is_undefined() {
                    call_args.push(groups_val);
                }
                let called = rt.call_value(realm, replace_val, JsValue::UNDEFINED, &call_args);
                let units = match called {
                    Ok(v) => {
                        rt.push_root(v);
                        let units = to_string_units(rt, realm, v);
                        rt.pop_roots(arg_root);
                        units
                    }
                    Err(err) => {
                        rt.pop_roots(arg_root);
                        Err(err)
                    }
                };
                units?
            } else {
                get_substitution_units(
                    rt,
                    realm,
                    &matched_units,
                    &s_units,
                    position,
                    &mut_captures,
                    groups_val,
                    &template_units,
                )?
            };
            if position >= next_source_position {
                out.extend_from_slice(&s_units[next_source_position..position]);
                out.extend_from_slice(&replacement);
                next_source_position = (position + matched_units.len()).min(s_units.len());
            }
        }
        out.extend_from_slice(&s_units[next_source_position..]);
        if out.len().saturating_mul(2) > crate::vm::MAX_SINGLE_ALLOC_BYTES {
            return Err(VmError::RangeError("Invalid string length".into()));
        }
        Ok(alloc_js_string_utf16(rt, &out))
    })();
    rt.pop_roots(root);
    out
}

fn proto_symbol_split(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "RegExp.prototype[Symbol.split] called on non-object".into(),
        ));
    };
    let limit = split_limit_value(rt, realm, args)?;
    let input_arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let s_val = to_string_value(rt, realm, input_arg)?;
    let s_units = value_string_units(rt, s_val);

    if get_compiled_regexp(rt, this).is_some() {
        let default_ctor = rt.get_global(realm, AtomId::REGEXP);
        let ctor = regexp_species_constructor(rt, realm, this, default_ctor)?;
        let flags_val = rt.get_object_prop_str(realm, obj_id, "flags")?;
        let flags_units = to_string_units(rt, realm, flags_val)?;
        let unicode_matching =
            flags_units.contains(&(b'u' as u16)) || flags_units.contains(&(b'v' as u16));
        let flags_string = String::from_utf16_lossy(&flags_units);
        let new_flags = if flags_units.contains(&(b'y' as u16)) {
            flags_string
        } else {
            format!("{flags_string}y")
        };
        let new_flags_val = rt.alloc_string_value(&new_flags);
        let root = rt.roots.len();
        rt.push_root(this);
        rt.push_root(ctor);
        rt.push_root(s_val);
        rt.push_root(new_flags_val);
        let out = (|| -> Result<JsValue, VmError> {
            let splitter = rt.construct_value(realm, ctor, &[this, new_flags_val])?;
            rt.push_root(splitter);
            if limit == 0 {
                return Ok(JsValue::from_array(rt.heap.alloc_array(Vec::new())));
            }
            let splitter_id = splitter
                .as_object()
                .ok_or_else(|| VmError::TypeError("RegExp splitter is not an object".into()))?;
            if s_units.is_empty() {
                let result = call_regexp_exec(rt, realm, splitter, s_val)?;
                return if result.is_null() {
                    Ok(JsValue::from_array(rt.heap.alloc_array(vec![s_val])))
                } else {
                    Ok(JsValue::from_array(rt.heap.alloc_array(Vec::new())))
                };
            }
            let mut parts: Vec<JsValue> = Vec::new();
            let mut p = 0usize;
            let mut q = 0usize;
            while q < s_units.len() {
                rt.tick_work()?;
                set_last_index_num(rt, realm, splitter_id, q as f64)?;
                let result = call_regexp_exec(rt, realm, splitter, s_val)?;
                if result.is_null() {
                    q = advance_string_index(&s_units, q, unicode_matching);
                    continue;
                }
                let index_val = get_result_prop(rt, realm, result, "index")?;
                let start_u16 = to_length_usize(rt, realm, index_val)?.min(s_units.len());
                let vals = exec_result_values(rt, realm, result)?;
                let matched = vals.first().copied().unwrap_or(JsValue::UNDEFINED);
                let matched_units = to_string_units(rt, realm, matched)?;
                let end_u16 = start_u16
                    .saturating_add(matched_units.len())
                    .min(s_units.len());
                if end_u16 == p {
                    q = advance_string_index(&s_units, q, unicode_matching);
                } else {
                    let piece = alloc_js_string_utf16(rt, &s_units[p..q]);
                    rt.push_root(piece);
                    parts.push(piece);
                    if parts.len() >= limit {
                        return Ok(JsValue::from_array(rt.heap.alloc_array(parts)));
                    }
                    p = end_u16;
                    for cap in vals.iter().skip(1) {
                        if parts.len() >= limit {
                            return Ok(JsValue::from_array(rt.heap.alloc_array(parts)));
                        }
                        if cap.is_undefined() {
                            parts.push(JsValue::UNDEFINED);
                        } else {
                            let units = to_string_units(rt, realm, *cap)?;
                            let v = alloc_js_string_utf16(rt, &units);
                            rt.push_root(v);
                            parts.push(v);
                        }
                    }
                    q = p;
                }
            }
            let tail = alloc_js_string_utf16(rt, &s_units[p..]);
            rt.push_root(tail);
            parts.push(tail);
            Ok(JsValue::from_array(rt.heap.alloc_array(parts)))
        })();
        rt.pop_roots(root);
        return out;
    }

    if limit == 0 {
        return Ok(JsValue::from_array(rt.heap.alloc_array(Vec::new())));
    }
    // Generic fallback for non-builtin regexp-like objects with an `exec` method.
    let root = rt.roots.len();
    rt.push_root(s_val);
    let out = (|| -> Result<JsValue, VmError> {
        let previous = rt.get_object_prop_str(realm, obj_id, "lastIndex")?;
        rt.push_root(previous);
        let mut parts: Vec<JsValue> = Vec::new();
        let mut p = 0usize;
        let mut q = 0usize;
        while q < s_units.len() {
            rt.tick_work()?;
            set_last_index_num(rt, realm, obj_id, q as f64)?;
            let result = call_regexp_exec(rt, realm, this, s_val)?;
            if result.is_null() {
                q = advance_string_index(&s_units, q, false);
                continue;
            }
            let index_val = get_result_prop(rt, realm, result, "index")?;
            let start_u16 = to_length_usize(rt, realm, index_val)?.min(s_units.len());
            let vals = exec_result_values(rt, realm, result)?;
            let matched = vals.first().copied().unwrap_or(JsValue::UNDEFINED);
            let matched_units = to_string_units(rt, realm, matched)?;
            let end_u16 = start_u16
                .saturating_add(matched_units.len())
                .min(s_units.len());
            if end_u16 == p {
                q = advance_string_index(&s_units, q, false);
            } else {
                let piece = alloc_js_string_utf16(rt, &s_units[p..q]);
                rt.push_root(piece);
                parts.push(piece);
                if parts.len() >= limit {
                    break;
                }
                p = end_u16;
                for cap in vals.iter().skip(1) {
                    if parts.len() >= limit {
                        break;
                    }
                    if cap.is_undefined() {
                        parts.push(JsValue::UNDEFINED);
                    } else {
                        let units = to_string_units(rt, realm, *cap)?;
                        let v = alloc_js_string_utf16(rt, &units);
                        rt.push_root(v);
                        parts.push(v);
                    }
                }
                q = p;
            }
        }
        if parts.len() < limit {
            let tail = alloc_js_string_utf16(rt, &s_units[p..]);
            rt.push_root(tail);
            parts.push(tail);
        }
        let _ = rt.set_object_prop_with_setter(realm, obj_id, AtomId::LAST_INDEX.into(), previous);
        Ok(JsValue::from_array(rt.heap.alloc_array(parts)))
    })();
    rt.pop_roots(root);
    out
}

fn proto_symbol_match_all(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "RegExp.prototype[Symbol.matchAll] called on non-object".into(),
        ));
    };
    let input_arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let input_val = to_string_value(rt, realm, input_arg)?;
    let global = get_bool_prop(rt, realm, obj_id, "global")?;
    let unicode = get_bool_prop(rt, realm, obj_id, "unicode")?
        || get_bool_prop(rt, realm, obj_id, "unicodeSets")?;
    let root = rt.roots.len();
    rt.push_root(input_val);
    let out = (|| -> Result<JsValue, VmError> {
        let mut results: Vec<JsValue> = Vec::new();
        if let Some((_, re)) = get_compiled_regexp(rt, this) {
            let s_units = value_string_units(rt, input_val);
            let mut cursor_u16 = if re.global || re.sticky {
                last_index_start(rt, obj_id)
            } else {
                0
            };
            let mut match_count = 0usize;
            loop {
                if cursor_u16 > s_units.len() {
                    break;
                }
                regex_match_step(rt, &mut match_count)?;
                let Some(groups) = exec_compiled(rt, &re, &s_units, cursor_u16)? else {
                    break;
                };
                let arr_val = build_match_result(rt, &s_units, &re, &groups);
                rt.push_root(arr_val);
                results.push(arr_val);
                let (sb, eb) = groups[0].unwrap();
                let end_u16 = eb;
                if sb == eb {
                    cursor_u16 =
                        advance_string_index(&s_units, end_u16, re.unicode || re.unicode_sets);
                } else {
                    cursor_u16 = end_u16;
                }
                if !re.global {
                    break;
                }
            }
        } else {
            if global {
                set_last_index_num(rt, realm, obj_id, 0.0)?;
            }
            let s_units = value_string_units(rt, input_val);
            loop {
                let result = call_regexp_exec(rt, realm, this, input_val)?;
                if result.is_null() {
                    break;
                }
                rt.push_root(result);
                let m0 = exec_match_units(rt, realm, result)?;
                results.push(result);
                if !global {
                    break;
                }
                if m0.is_empty() {
                    let li = get_last_index_num(rt, realm, obj_id)?;
                    let idx = if li.is_infinite() {
                        s_units.len()
                    } else if li <= 0.0 {
                        0
                    } else {
                        (li as usize).min(s_units.len())
                    };
                    let next = advance_string_index(&s_units, idx, unicode);
                    set_last_index_num(rt, realm, obj_id, next as f64)?;
                }
            }
        }
        let arr_val = rt.alloc_array(results);
        let proto = rt.realms[realm.0 as usize].object_proto;
        let iter_obj = rt.heap.alloc_object(Some(proto));
        rt.heap.set_own_property(iter_obj, AtomId::VALUE, arr_val);
        let idx_atom = rt.atoms.intern("__idx");
        rt.heap
            .set_own_property(iter_obj, idx_atom, JsValue::from_int32(0));
        define_method(rt, iter_obj, "next", match_all_next);
        let self_fn = rt.heap.register_native_fn(AtomId::ITERATOR, match_all_self);
        rt.heap.set_own_property_with_flags(
            iter_obj,
            crate::arena::SymbolId::ITERATOR.into(),
            JsValue::from_native_fn(self_fn),
            PropertyFlags::BUILTIN_METHOD,
        );
        Ok(JsValue::from_object(iter_obj))
    })();
    rt.pop_roots(root);
    out
}

fn regex_match_step(rt: &mut Runtime, count: &mut usize) -> Result<(), VmError> {
    rt.tick_work()?;
    *count += 1;
    if (*count & 1023) == 0 {
        rt.gc_safepoint()?;
    }
    Ok(())
}

fn match_all_self(
    _rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(this)
}

fn match_all_next(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(iter_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "iterator.next called on non-object".into(),
        ));
    };
    let arr_val = rt.heap.get_property(iter_id, AtomId::VALUE);
    let idx_atom = rt.atoms.intern("__idx");
    let idx = rt
        .heap
        .get_property(iter_id, idx_atom)
        .as_int32()
        .unwrap_or(0) as usize;
    let proto = rt.realms[realm.0 as usize].object_proto;
    let res = rt.heap.alloc_object(Some(proto));
    if let Some(arr_id) = arr_val.as_array() {
        let len = rt.heap.arrays.get(arr_id.0).elements.len();
        if idx < len {
            let v = rt.heap.arrays.get(arr_id.0).elements[idx];
            rt.heap
                .set_own_property(iter_id, idx_atom, JsValue::from_int32((idx + 1) as i32));
            rt.heap.set_own_property(res, AtomId::VALUE, v);
            rt.heap.set_own_property(res, AtomId::DONE, JsValue::FALSE);
            return Ok(JsValue::from_object(res));
        }
    }
    rt.heap
        .set_own_property(res, AtomId::VALUE, JsValue::UNDEFINED);
    rt.heap.set_own_property(res, AtomId::DONE, JsValue::TRUE);
    Ok(JsValue::from_object(res))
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
    let (pattern, flags, source_units) =
        regexp_source_and_flags(rt, realm, pattern_arg, flags_arg)?;
    let mut compiled = CompiledRegExp::compile(&pattern, &flags).map_err(VmError::SyntaxError)?;
    compiled.source_units = source_units;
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
    let source_units = crate::regexp::escape_regexp_source(&re.source_units);
    let mut out = Vec::with_capacity(source_units.len() + re.flags.len() + 2);
    out.push(u16::from(b'/'));
    out.extend_from_slice(&source_units);
    out.push(u16::from(b'/'));
    out.extend(re.flags.encode_utf16());
    Ok(alloc_js_string_utf16(rt, &out))
}
