use js_common::AtomId;

use crate::arena::RealmId;
use crate::builtins::define_method;
use crate::embedder::VmError;
use crate::shape::{PropKey, PropertyFlags};
use crate::string::{alloc_js_string_utf16, js_string_utf16};
use crate::value::JsValue;
use crate::vm::Runtime;

fn string_units(rt: &Runtime, val: JsValue) -> Vec<u16> {
    if let Some(units) = js_string_utf16(rt, val) {
        return units;
    }
    if let Some(obj_id) = val.as_object() {
        if let Some(string_val) = rt.string_wrapper_value(obj_id) {
            if let Some(units) = js_string_utf16(rt, string_val) {
                return units;
            }
        }
    }
    rt.format_value(val).encode_utf16().collect()
}

fn require_string_this(rt: &Runtime, this: JsValue) -> Result<JsValue, VmError> {
    if this.is_string() {
        return Ok(this);
    }
    if let Some(obj_id) = this.as_object() {
        if let Some(string_val) = rt.string_wrapper_value(obj_id) {
            return Ok(string_val);
        }
    }
    Err(VmError::TypeError(
        "String.prototype method called on non-string receiver".into(),
    ))
}

fn to_primitive_string_hint(
    rt: &mut Runtime,
    realm: RealmId,
    val: JsValue,
) -> Result<JsValue, VmError> {
    let Some(obj_id) = val.as_object() else {
        return Ok(val);
    };
    let root = rt.push_root(val);
    let result = (|| -> Result<JsValue, VmError> {
        let to_prim = rt.get_object_prop_with_getter(
            realm,
            obj_id,
            PropKey::Symbol(crate::arena::SymbolId::TO_PRIMITIVE),
        )?;
        if !to_prim.is_nullish() {
            if !rt.is_callable_value(to_prim) {
                return Err(VmError::TypeError("@@toPrimitive is not a function".into()));
            }
            let hint_val = rt.alloc_string_value("string");
            let mark = rt.push_root(hint_val);
            let res = rt.call_value(realm, to_prim, val, &[hint_val]);
            rt.pop_roots(mark);
            let prim = res?;
            if prim.is_object() || prim.is_array() || prim.is_function() {
                return Err(VmError::TypeError(
                    "Cannot convert object to primitive value".into(),
                ));
            }
            return Ok(prim);
        }
        for m_atom in [AtomId::TO_STRING, AtomId::VALUE_OF] {
            let m = rt.get_object_prop_with_getter(realm, obj_id, m_atom.into())?;
            if rt.is_callable_value(m) {
                let mark = rt.push_root(m);
                let res = rt.call_value(realm, m, val, &[]);
                rt.pop_roots(mark);
                let prim = res?;
                if !prim.is_object() && !prim.is_array() && !prim.is_function() {
                    return Ok(prim);
                }
            }
        }
        Err(VmError::TypeError(
            "Cannot convert object to primitive value".into(),
        ))
    })();
    rt.pop_roots(root);
    result
}

fn to_string_units_spec(
    rt: &mut Runtime,
    realm: RealmId,
    val: JsValue,
) -> Result<Vec<u16>, VmError> {
    let prim = if val.is_object() || val.is_array() || val.is_function() {
        to_primitive_string_hint(rt, realm, val)?
    } else {
        val
    };
    if prim.is_symbol() {
        return Err(VmError::TypeError(
            "Cannot convert a Symbol value to a string".into(),
        ));
    }
    if prim.is_string() {
        return Ok(js_string_utf16(rt, prim).unwrap_or_default());
    }
    Ok(rt.format_value(prim).encode_utf16().collect())
}

fn require_this_string_units(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
) -> Result<Vec<u16>, VmError> {
    if this.is_nullish() {
        return Err(VmError::TypeError(
            "String.prototype method called on null or undefined".into(),
        ));
    }
    if this.is_string() {
        return Ok(js_string_utf16(rt, this).unwrap_or_default());
    }
    to_string_units_spec(rt, realm, this)
}

fn require_this_string_value(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
) -> Result<JsValue, VmError> {
    if this.is_nullish() {
        return Err(VmError::TypeError(
            "String.prototype method called on null or undefined".into(),
        ));
    }
    if this.is_string() {
        return Ok(this);
    }
    let units = to_string_units_spec(rt, realm, this)?;
    Ok(alloc_js_string_utf16(rt, &units))
}

fn ensure_string_output(rt: &mut Runtime, byte_len: usize, message: &str) -> Result<(), VmError> {
    if byte_len > crate::vm::MAX_SINGLE_ALLOC_BYTES {
        return Err(VmError::RangeError(message.into()));
    }
    rt.ensure_heap_bytes(byte_len.saturating_mul(2).saturating_add(24))
}

fn push_char_utf16(units: &mut Vec<u16>, ch: char) {
    let mut buf = [0u16; 2];
    units.extend_from_slice(ch.encode_utf16(&mut buf));
}

/// Decodes one Unicode code point starting at `i`, returning the code point and
/// the number of UTF-16 code units consumed. Lone surrogates are returned as
/// their own code point with width 1.
fn next_code_point(units: &[u16], i: usize) -> (u32, usize) {
    let unit = units[i];
    if (0xD800..=0xDBFF).contains(&unit) {
        if let Some(&low) = units.get(i + 1) {
            if (0xDC00..=0xDFFF).contains(&low) {
                let cp = 0x1_0000 + (((unit - 0xD800) as u32) << 10) + (low - 0xDC00) as u32;
                return (cp, 2);
            }
        }
    }
    (unit as u32, 1)
}

fn prev_code_point(units: &[u16], end: usize) -> (u32, usize) {
    let unit = units[end - 1];
    if (0xDC00..=0xDFFF).contains(&unit) && end >= 2 {
        let high = units[end - 2];
        if (0xD800..=0xDBFF).contains(&high) {
            let cp = 0x1_0000 + (((high - 0xD800) as u32) << 10) + (unit - 0xDC00) as u32;
            return (cp, 2);
        }
    }
    (unit as u32, 1)
}

fn is_js_whitespace(cp: u32) -> bool {
    matches!(
        cp,
        0x0009..=0x000D
            | 0x0020
            | 0x00A0
            | 0x1680
            | 0x2000..=0x200A
            | 0x2028
            | 0x2029
            | 0x202F
            | 0x205F
            | 0x3000
            | 0xFEFF
    )
}

fn trim_units(units: &[u16], trim_start: bool, trim_end: bool) -> (usize, usize) {
    let mut start = 0usize;
    let mut end = units.len();
    if trim_start {
        while start < end {
            let (cp, width) = next_code_point(units, start);
            if is_js_whitespace(cp) {
                start += width;
            } else {
                break;
            }
        }
    }
    if trim_end {
        while end > start {
            let (cp, width) = prev_code_point(units, end);
            if is_js_whitespace(cp) {
                end -= width;
            } else {
                break;
            }
        }
    }
    (start, end)
}

fn find_units_from(hay: &[u16], needle: &[u16], start: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(start.min(hay.len()));
    }
    if start > hay.len() || needle.len() > hay.len() {
        return None;
    }
    let last = hay.len() - needle.len();
    (start..=last).find(|&i| hay[i..i + needle.len()] == *needle)
}

fn map_case_units(units: &[u16], upper: bool) -> Vec<u16> {
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0usize;
    while i < units.len() {
        let (cp, width) = next_code_point(units, i);
        if let Some(ch) = char::from_u32(cp) {
            if upper {
                for mapped in ch.to_uppercase() {
                    push_char_utf16(&mut out, mapped);
                }
            } else {
                for mapped in ch.to_lowercase() {
                    push_char_utf16(&mut out, mapped);
                }
            }
        } else {
            out.extend_from_slice(&units[i..i + width]);
        }
        i += width;
    }
    out
}

fn split_limit(args: &[JsValue]) -> usize {
    match args.get(1) {
        None => usize::MAX,
        Some(v) if v.is_undefined() => usize::MAX,
        Some(v) => {
            let n = v.to_number_lossy();
            if !n.is_finite() || n == 0.0 {
                return 0;
            }
            n.trunc().rem_euclid(4_294_967_296.0) as usize
        }
    }
}

fn invoke_string_replacer_units(
    rt: &mut Runtime,
    realm: RealmId,
    repl_fn: JsValue,
    s_units: &[u16],
    start: usize,
    end: usize,
) -> Result<Vec<u16>, VmError> {
    let root = rt.push_root(repl_fn);
    let matched = alloc_js_string_utf16(rt, &s_units[start..end]);
    rt.push_root(matched);
    let full = alloc_js_string_utf16(rt, s_units);
    rt.push_root(full);
    let call_args = [matched, JsValue::from_int32(start as i32), full];
    let res = rt.call_value(realm, repl_fn, JsValue::UNDEFINED, &call_args);
    rt.pop_roots(root);
    let val = res?;
    to_string_units_spec(rt, realm, val)
}

fn expand_string_replacement(
    rt: &mut Runtime,
    repl: &[u16],
    s_units: &[u16],
    match_start: usize,
    match_end: usize,
) -> Result<Vec<u16>, VmError> {
    let mut out = Vec::with_capacity(repl.len());
    let mut i = 0usize;
    let mut work = 0usize;
    while i < repl.len() {
        rt.work_step(&mut work)?;
        if repl[i] == b'$' as u16 && i + 1 < repl.len() {
            match repl[i + 1] {
                0x24 => {
                    out.push(0x24);
                    i += 2;
                    continue;
                }
                0x26 => {
                    out.extend_from_slice(&s_units[match_start..match_end]);
                    i += 2;
                    continue;
                }
                0x60 => {
                    out.extend_from_slice(&s_units[..match_start]);
                    i += 2;
                    continue;
                }
                0x27 => {
                    out.extend_from_slice(&s_units[match_end..]);
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        out.push(repl[i]);
        i += 1;
    }
    Ok(out)
}

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let (obj_proto, str_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (r.object_proto, r.string_proto)
    };

    define_method(rt, str_proto, "charAt", proto_char_at);
    define_method(rt, str_proto, "charCodeAt", proto_char_code_at);
    define_method(rt, str_proto, "codePointAt", proto_code_point_at);
    define_method(rt, str_proto, "at", proto_at);
    define_method(rt, str_proto, "slice", proto_slice);
    define_method(rt, str_proto, "substring", proto_substring);
    define_method(rt, str_proto, "substr", proto_substr);
    define_method(rt, str_proto, "indexOf", proto_index_of);
    define_method(rt, str_proto, "lastIndexOf", proto_last_index_of);
    define_method(rt, str_proto, "includes", proto_includes);
    define_method(rt, str_proto, "startsWith", proto_starts_with);
    define_method(rt, str_proto, "endsWith", proto_ends_with);
    define_method(rt, str_proto, "trim", proto_trim);
    define_method(rt, str_proto, "trimStart", proto_trim_start);
    define_method(rt, str_proto, "trimEnd", proto_trim_end);
    define_method(rt, str_proto, "toLowerCase", proto_to_lower);
    define_method(rt, str_proto, "toUpperCase", proto_to_upper);
    define_method(rt, str_proto, "toLocaleLowerCase", proto_to_lower);
    define_method(rt, str_proto, "toLocaleUpperCase", proto_to_upper);
    define_method(rt, str_proto, "localeCompare", proto_locale_compare);
    define_method(rt, str_proto, "normalize", proto_normalize);
    define_method(rt, str_proto, "isWellFormed", proto_is_well_formed);
    define_method(rt, str_proto, "toWellFormed", proto_to_well_formed);
    define_method(rt, str_proto, "repeat", proto_repeat);
    define_method(rt, str_proto, "padStart", proto_pad_start);
    define_method(rt, str_proto, "padEnd", proto_pad_end);
    define_method(rt, str_proto, "split", proto_split);
    define_method(rt, str_proto, "replace", proto_replace);
    define_method(rt, str_proto, "replaceAll", proto_replace_all);
    define_method(rt, str_proto, "match", proto_match);
    define_method(rt, str_proto, "matchAll", proto_match_all);
    define_method(rt, str_proto, "search", proto_search);
    define_method(rt, str_proto, "concat", proto_concat);
    define_method(rt, str_proto, "toString", proto_to_string);
    define_method(rt, str_proto, "valueOf", proto_value_of);
    let iter_fn = rt
        .heap
        .register_native_fn(AtomId::ITERATOR, proto_string_iterator);
    rt.heap.set_own_property_with_flags(
        str_proto,
        crate::arena::SymbolId::ITERATOR.into(),
        JsValue::from_native_fn(iter_fn),
        PropertyFlags::BUILTIN_METHOD,
    );

    let ctor_id = rt.heap.register_native_ctor(AtomId::STRING, ctor_string);
    let ctor_val = JsValue::from_native_fn(ctor_id);
    let backing = rt.heap.ensure_native_backing_object(ctor_id, obj_proto);
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(str_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        str_proto,
        AtomId::CONSTRUCTOR.into(),
        ctor_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    define_method(rt, backing, "fromCharCode", static_from_char_code);
    define_method(rt, backing, "fromCodePoint", static_from_code_point);
    define_method(rt, backing, "raw", static_raw);

    let name = rt.atoms.intern("String");
    rt.set_global(realm, name, ctor_val);
}

fn ctor_string(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(&first) = args.first() else {
        return Ok(JsValue::EMPTY_STR);
    };
    if first.is_symbol() {
        let s = rt.format_value(first);
        return Ok(rt.alloc_string_value(&s));
    }
    let prim = if Runtime::is_object_like(first) {
        rt.to_primitive(realm, first, "string")?
    } else {
        first
    };
    if prim.is_symbol() {
        return Err(VmError::TypeError(
            "Cannot convert a Symbol value to a string".into(),
        ));
    }
    if prim.is_string() {
        return Ok(prim);
    }
    let s = rt.format_value(prim);
    Ok(rt.alloc_string_value(&s))
}

fn static_from_char_code(
    rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if args.len().saturating_mul(2) > crate::vm::MAX_SINGLE_ALLOC_BYTES {
        return Err(VmError::RangeError("Invalid string length".into()));
    }
    ensure_string_output(rt, args.len().saturating_mul(2), "Invalid string length")?;
    let mut units = Vec::with_capacity(args.len());
    let mut work = 0usize;
    for &a in args {
        rt.work_step(&mut work)?;
        let code = (a.to_number_lossy() as i32 as u32) & 0xFFFF;
        units.push(code as u16);
    }
    Ok(alloc_js_string_utf16(rt, &units))
}

fn static_from_code_point(
    rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let mut units = Vec::with_capacity(args.len());
    let mut work = 0usize;
    for &a in args {
        rt.work_step(&mut work)?;
        let n = a.to_number_lossy();
        if !n.is_finite() || n.fract() != 0.0 || n < 0.0 || n > 0x10_FFFF as f64 {
            return Err(VmError::RangeError(format!("Invalid code point {n}")));
        }
        let code = n as u32;
        if code <= 0xFFFF {
            units.push(code as u16);
        } else {
            let code = code - 0x1_0000;
            units.push(0xD800 + ((code >> 10) as u16));
            units.push(0xDC00 + ((code & 0x3FF) as u16));
        }
    }
    Ok(alloc_js_string_utf16(rt, &units))
}

fn static_raw(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let tpl = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if tpl.is_nullish() {
        return Err(VmError::TypeError(
            "Cannot convert undefined or null to object".into(),
        ));
    }
    let raw_atom = rt.atoms.intern("raw");
    let raw_val = if let Some(arr_id) = tpl.as_array() {
        if let Some(p) = rt.heap.arrays.get(arr_id.0).props {
            rt.get_object_prop_with_getter(realm, p, raw_atom.into())?
        } else {
            JsValue::UNDEFINED
        }
    } else if let Some(obj_id) = tpl.as_object() {
        rt.get_object_prop_with_getter(realm, obj_id, raw_atom.into())?
    } else {
        JsValue::UNDEFINED
    };
    if raw_val.is_nullish() {
        return Err(VmError::TypeError(
            "Cannot convert undefined or null to object".into(),
        ));
    }
    let mut out: Vec<u16> = Vec::new();
    let subs = if args.len() > 1 { &args[1..] } else { &[] };
    let mut_append = |rt: &mut Runtime, out: &mut Vec<u16>, val: JsValue| -> Result<(), VmError> {
        let units = to_string_units_spec(rt, realm, val)?;
        out.extend_from_slice(&units);
        Ok(())
    };
    let mut work = 0usize;
    if let Some(raw_arr) = raw_val.as_array() {
        let elems = rt.heap.arrays.get(raw_arr.0).elements.clone();
        let len = elems.len();
        for (i, el) in elems.into_iter().enumerate() {
            rt.work_step(&mut work)?;
            if (work & 1023) == 0 {
                ensure_string_output(rt, out.len().saturating_mul(2), "Invalid string length")?;
            }
            mut_append(rt, &mut out, el)?;
            if i + 1 < len {
                if let Some(&sub) = subs.get(i) {
                    mut_append(rt, &mut out, sub)?;
                }
            }
        }
    } else if let Some(raw_obj) = raw_val.as_object() {
        let len_val = rt.get_object_prop_with_getter(realm, raw_obj, AtomId::LENGTH.into())?;
        let len = len_val.to_number_lossy().max(0.0) as usize;
        for i in 0..len {
            rt.work_step(&mut work)?;
            if (work & 1023) == 0 {
                ensure_string_output(rt, out.len().saturating_mul(2), "Invalid string length")?;
            }
            let k_atom = rt.atoms.intern(&i.to_string());
            let el = rt.get_object_prop_with_getter(realm, raw_obj, k_atom.into())?;
            mut_append(rt, &mut out, el)?;
            if i + 1 < len {
                if let Some(&sub) = subs.get(i) {
                    mut_append(rt, &mut out, sub)?;
                }
            }
        }
    } else if raw_val.is_string() {
        let units = string_units(rt, raw_val);
        let len = units.len();
        for (i, unit) in units.into_iter().enumerate() {
            rt.work_step(&mut work)?;
            if (work & 1023) == 0 {
                ensure_string_output(rt, out.len().saturating_mul(2), "Invalid string length")?;
            }
            out.push(unit);
            if i + 1 < len {
                if let Some(&sub) = subs.get(i) {
                    mut_append(rt, &mut out, sub)?;
                }
            }
        }
    }
    ensure_string_output(rt, out.len().saturating_mul(2), "Invalid string length")?;
    Ok(alloc_js_string_utf16(rt, &out))
}

fn proto_to_string(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    require_string_this(rt, this)
}

fn proto_value_of(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    require_string_this(rt, this)
}

fn proto_char_at(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let idx = args
        .first()
        .map(|v| v.to_number_lossy() as isize)
        .unwrap_or(0);
    if idx < 0 {
        return Ok(JsValue::EMPTY_STR);
    }
    let units = require_this_string_units(rt, _r, this)?;
    if (idx as usize) >= units.len() {
        return Ok(JsValue::EMPTY_STR);
    }
    Ok(alloc_js_string_utf16(
        rt,
        &units[idx as usize..idx as usize + 1],
    ))
}

fn proto_char_code_at(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let idx = args
        .first()
        .map(|v| v.to_number_lossy() as isize)
        .unwrap_or(0);
    if idx < 0 {
        return Ok(JsValue::NAN);
    }
    let units = require_this_string_units(rt, _r, this)?;
    match units.get(idx as usize) {
        Some(&u) => Ok(JsValue::from_int32(u as i32)),
        None => Ok(JsValue::NAN),
    }
}

fn proto_code_point_at(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let idx = args
        .first()
        .map(|v| v.to_number_lossy() as isize)
        .unwrap_or(0);
    if idx < 0 {
        return Ok(JsValue::UNDEFINED);
    }
    let units = require_this_string_units(rt, _r, this)?;
    let Some(&unit) = units.get(idx as usize) else {
        return Ok(JsValue::UNDEFINED);
    };
    let cp = if (0xD800..=0xDBFF).contains(&unit) {
        match units.get(idx as usize + 1) {
            Some(&low) if (0xDC00..=0xDFFF).contains(&low) => {
                0x1_0000 + (((unit - 0xD800) as u32) << 10) + (low - 0xDC00) as u32
            }
            _ => unit as u32,
        }
    } else {
        unit as u32
    };
    Ok(JsValue::from_int32(cp as i32))
}

fn proto_at(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let units = require_this_string_units(rt, _r, this)?;
    let len = units.len() as i64;
    let raw = args
        .first()
        .map(|v| v.to_number_lossy() as i64)
        .unwrap_or(0);
    let idx = if raw < 0 { len + raw } else { raw };
    if idx < 0 || idx >= len {
        Ok(JsValue::UNDEFINED)
    } else {
        Ok(alloc_js_string_utf16(
            rt,
            &units[idx as usize..idx as usize + 1],
        ))
    }
}

fn clamp_u16_idx(idx: i64, len: usize) -> usize {
    if idx < 0 {
        (len as i64 + idx).max(0) as usize
    } else {
        (idx as usize).min(len)
    }
}

fn proto_slice(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let units = require_this_string_units(rt, _r, this)?;
    let len = units.len();
    let start = args
        .first()
        .map(|v| clamp_u16_idx(v.to_number_lossy() as i64, len))
        .unwrap_or(0);
    let end = args
        .get(1)
        .filter(|v| !v.is_undefined())
        .map(|v| clamp_u16_idx(v.to_number_lossy() as i64, len))
        .unwrap_or(len);
    if start < end {
        Ok(alloc_js_string_utf16(rt, &units[start..end]))
    } else {
        Ok(JsValue::EMPTY_STR)
    }
}

fn proto_substring(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let units = require_this_string_units(rt, _r, this)?;
    let len = units.len();
    let mut start = args
        .first()
        .map(|v| (v.to_number_lossy().max(0.0) as usize).min(len))
        .unwrap_or(0);
    let mut end = args
        .get(1)
        .filter(|v| !v.is_undefined())
        .map(|v| (v.to_number_lossy().max(0.0) as usize).min(len))
        .unwrap_or(len);
    if start > end {
        std::mem::swap(&mut start, &mut end);
    }
    Ok(alloc_js_string_utf16(rt, &units[start..end]))
}

fn proto_substr(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let units = require_this_string_units(rt, _r, this)?;
    let len = units.len() as isize;
    let mut start = args
        .first()
        .map(|v| v.to_number_lossy())
        .map(|n| if n.is_nan() { 0 } else { n.trunc() as isize })
        .unwrap_or(0);
    if start < 0 {
        start = (len + start).max(0);
    } else if start > len {
        start = len;
    }
    let count = match args.get(1) {
        None => len - start,
        Some(v) if v.is_undefined() => len - start,
        Some(v) => {
            let n = v.to_number_lossy();
            if n.is_nan() || n <= 0.0 {
                0
            } else {
                (n.trunc() as isize).min(len - start)
            }
        }
    };
    let s_idx = start as usize;
    let e_idx = (start + count) as usize;
    Ok(alloc_js_string_utf16(rt, &units[s_idx..e_idx]))
}

fn arg_string_units(
    rt: &mut Runtime,
    realm: RealmId,
    args: &[JsValue],
    index: usize,
) -> Result<Vec<u16>, VmError> {
    match args.get(index) {
        Some(&v) => to_string_units_spec(rt, realm, v),
        None => Ok("undefined".encode_utf16().collect()),
    }
}

fn clamp_start_position(args: &[JsValue], index: usize, len: usize) -> usize {
    match args.get(index) {
        None => 0,
        Some(v) if v.is_undefined() => 0,
        Some(v) => {
            let n = v.to_number_lossy();
            if n.is_nan() || n <= 0.0 {
                0
            } else if n == f64::INFINITY || n >= len as f64 {
                len
            } else {
                n.trunc() as usize
            }
        }
    }
}

fn clamp_end_position(args: &[JsValue], index: usize, len: usize) -> usize {
    match args.get(index) {
        None => len,
        Some(v) if v.is_undefined() => len,
        Some(v) => {
            let n = v.to_number_lossy();
            if n.is_nan() || n <= 0.0 {
                0
            } else if n == f64::INFINITY || n >= len as f64 {
                len
            } else {
                n.trunc() as usize
            }
        }
    }
}

fn proto_index_of(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let hay_units = require_this_string_units(rt, _r, this)?;
    let needle_units = arg_string_units(rt, _r, args, 0)?;
    let from = clamp_start_position(args, 1, hay_units.len());
    if needle_units.is_empty() {
        return Ok(JsValue::from_int32(from.min(hay_units.len()) as i32));
    }
    if from > hay_units.len() || needle_units.len() > hay_units.len() {
        return Ok(JsValue::from_int32(-1));
    }
    let mut work = 0usize;
    for i in from..=(hay_units.len() - needle_units.len()) {
        rt.work_step(&mut work)?;
        if hay_units[i..i + needle_units.len()] == needle_units[..] {
            return Ok(JsValue::from_int32(i as i32));
        }
    }
    Ok(JsValue::from_int32(-1))
}

fn proto_last_index_of(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let hay_units = require_this_string_units(rt, _r, this)?;
    let needle_units = arg_string_units(rt, _r, args, 0)?;
    let pos = match args.get(1) {
        None => f64::INFINITY,
        Some(v) if v.is_undefined() => f64::INFINITY,
        Some(v) => {
            let n = v.to_number_lossy();
            if n.is_nan() {
                f64::INFINITY
            } else {
                n.trunc()
            }
        }
    };
    if pos < 0.0 {
        return Ok(JsValue::from_int32(-1));
    }
    let max_pos = if pos.is_infinite() {
        hay_units.len()
    } else {
        (pos as usize).min(hay_units.len())
    };
    if needle_units.is_empty() {
        return Ok(JsValue::from_int32(max_pos as i32));
    }
    if needle_units.len() > hay_units.len() {
        return Ok(JsValue::from_int32(-1));
    }
    let last_start = (hay_units.len() - needle_units.len()).min(max_pos);
    let mut work = 0usize;
    for i in (0..=last_start).rev() {
        rt.work_step(&mut work)?;
        if hay_units[i..i + needle_units.len()] == needle_units[..] {
            return Ok(JsValue::from_int32(i as i32));
        }
    }
    Ok(JsValue::from_int32(-1))
}

fn proto_includes(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let hay_units = require_this_string_units(rt, _r, this)?;
    let needle_units = arg_string_units(rt, _r, args, 0)?;
    let from = clamp_start_position(args, 1, hay_units.len());
    if from > hay_units.len() {
        return Ok(JsValue::from_bool(false));
    }
    Ok(JsValue::from_bool(
        find_units_from(&hay_units, &needle_units, from).is_some(),
    ))
}

fn proto_starts_with(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let hay_units = require_this_string_units(rt, _r, this)?;
    let needle_units = arg_string_units(rt, _r, args, 0)?;
    let start = clamp_start_position(args, 1, hay_units.len());
    let matches = start + needle_units.len() <= hay_units.len()
        && hay_units[start..start + needle_units.len()] == needle_units[..];
    Ok(JsValue::from_bool(matches))
}

fn proto_ends_with(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let hay_units = require_this_string_units(rt, _r, this)?;
    let needle_units = arg_string_units(rt, _r, args, 0)?;
    let end = clamp_end_position(args, 1, hay_units.len());
    let matches =
        needle_units.len() <= end && hay_units[end - needle_units.len()..end] == needle_units[..];
    Ok(JsValue::from_bool(matches))
}

fn trim_with(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    start: bool,
    end: bool,
) -> Result<JsValue, VmError> {
    let units = require_this_string_units(rt, realm, this)?;
    let (from, to) = trim_units(&units, start, end);
    if from >= to {
        Ok(JsValue::EMPTY_STR)
    } else {
        Ok(alloc_js_string_utf16(rt, &units[from..to]))
    }
}

fn proto_trim(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    trim_with(rt, _r, this, true, true)
}

fn proto_trim_start(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    trim_with(rt, _r, this, true, false)
}

fn proto_trim_end(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    trim_with(rt, _r, this, false, true)
}

fn proto_to_lower(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let units = require_this_string_units(rt, _r, this)?;
    let mapped = map_case_units(&units, false);
    Ok(alloc_js_string_utf16(rt, &mapped))
}

fn proto_to_upper(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let units = require_this_string_units(rt, _r, this)?;
    let mapped = map_case_units(&units, true);
    Ok(alloc_js_string_utf16(rt, &mapped))
}

fn proto_locale_compare(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let left = require_this_string_units(rt, _r, this)?;
    let right = arg_string_units(rt, _r, args, 0)?;
    let result = match left.cmp(&right) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    };
    Ok(JsValue::from_int32(result))
}

fn proto_normalize(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let units = require_this_string_units(rt, _r, this)?;
    let form_units: Vec<u16> = match args.first() {
        None => "NFC".encode_utf16().collect(),
        Some(v) if v.is_undefined() => "NFC".encode_utf16().collect(),
        Some(_) => arg_string_units(rt, _r, args, 0)?,
    };
    let valid = ["NFC", "NFD", "NFKC", "NFKD"]
        .iter()
        .any(|form| form.encode_utf16().eq(form_units.iter().copied()));
    if !valid {
        return Err(VmError::RangeError(
            "The normalization form should be one of NFC, NFD, NFKC, NFKD.".into(),
        ));
    }
    // No Unicode normalization tables are bundled; normalization is the
    // identity function while still validating the receiver and form.
    ensure_string_output(rt, units.len(), "Invalid string length")?;
    Ok(alloc_js_string_utf16(rt, &units))
}

fn proto_is_well_formed(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let units = require_this_string_units(rt, _r, this)?;
    let mut i = 0usize;
    while i < units.len() {
        let unit = units[i];
        if (0xD800..=0xDBFF).contains(&unit) {
            if i + 1 < units.len() && (0xDC00..=0xDFFF).contains(&units[i + 1]) {
                i += 2;
            } else {
                return Ok(JsValue::FALSE);
            }
        } else if (0xDC00..=0xDFFF).contains(&unit) {
            return Ok(JsValue::FALSE);
        } else {
            i += 1;
        }
    }
    Ok(JsValue::TRUE)
}

fn proto_to_well_formed(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let units = require_this_string_units(rt, _r, this)?;
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0usize;
    while i < units.len() {
        let unit = units[i];
        if (0xD800..=0xDBFF).contains(&unit) {
            if i + 1 < units.len() && (0xDC00..=0xDFFF).contains(&units[i + 1]) {
                out.push(unit);
                out.push(units[i + 1]);
                i += 2;
            } else {
                out.push(0xFFFD);
                i += 1;
            }
        } else if (0xDC00..=0xDFFF).contains(&unit) {
            out.push(0xFFFD);
            i += 1;
        } else {
            out.push(unit);
            i += 1;
        }
    }
    ensure_string_output(rt, out.len(), "Invalid string length")?;
    Ok(alloc_js_string_utf16(rt, &out))
}

fn proto_repeat(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let units = require_this_string_units(rt, _r, this)?;
    let n = args.first().map(|v| v.to_number_lossy()).unwrap_or(0.0);
    if !n.is_finite() || n < 0.0 {
        return Err(VmError::RangeError("invalid repeat count".into()));
    }
    if units.is_empty() || n == 0.0 {
        return Ok(JsValue::EMPTY_STR);
    }
    let count_f = n.trunc();
    if count_f > crate::vm::MAX_SINGLE_ALLOC_BYTES as f64 {
        return Err(VmError::RangeError("Invalid string length".into()));
    }
    let count = count_f as usize;
    let total_units = units
        .len()
        .checked_mul(count)
        .ok_or_else(|| VmError::RangeError("Invalid string length".into()))?;
    if total_units > crate::vm::MAX_SINGLE_ALLOC_BYTES {
        return Err(VmError::RangeError("Invalid string length".into()));
    }
    ensure_string_output(rt, total_units, "Invalid string length")?;
    let mut out = Vec::with_capacity(total_units);
    let mut work = 0usize;
    for _ in 0..count {
        rt.work_step(&mut work)?;
        out.extend_from_slice(&units);
    }
    Ok(alloc_js_string_utf16(rt, &out))
}

fn pad_target(args: &[JsValue]) -> Result<usize, VmError> {
    let raw = args.first().map(|v| v.to_number_lossy()).unwrap_or(0.0);
    let max_units = crate::vm::MAX_SINGLE_ALLOC_BYTES / 4;
    if raw.is_nan() || raw <= 0.0 {
        return Ok(0);
    }
    if !raw.is_finite() || raw.trunc() > max_units as f64 {
        return Err(VmError::RangeError("Invalid string length".into()));
    }
    Ok(raw.trunc() as usize)
}

fn build_padding(
    rt: &mut Runtime,
    target: usize,
    cur_len: usize,
    fill_units: &[u16],
) -> Result<Vec<u16>, VmError> {
    if cur_len >= target || fill_units.is_empty() {
        return Ok(Vec::new());
    }
    let pad_needed = target - cur_len;
    ensure_string_output(rt, target.saturating_mul(2), "Invalid string length")?;
    let mut pad = Vec::with_capacity(pad_needed);
    let mut work = 0usize;
    while pad.len() < pad_needed {
        for &u in fill_units {
            if pad.len() >= pad_needed {
                break;
            }
            rt.work_step(&mut work)?;
            pad.push(u);
        }
    }
    Ok(pad)
}

fn proto_pad_start(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let units = require_this_string_units(rt, _r, this)?;
    let target = pad_target(args)?;
    let fill_units = match args.get(1) {
        Some(v) if !v.is_undefined() => to_string_units_spec(rt, _r, *v)?,
        _ => vec![u16::from(b' ')],
    };
    let cur_len = units.len();
    if cur_len >= target || fill_units.is_empty() {
        return Ok(alloc_js_string_utf16(rt, &units));
    }
    let pad = build_padding(rt, target, cur_len, &fill_units)?;
    let mut out = Vec::with_capacity(pad.len() + units.len());
    out.extend_from_slice(&pad);
    out.extend_from_slice(&units);
    Ok(alloc_js_string_utf16(rt, &out))
}

fn proto_pad_end(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let units = require_this_string_units(rt, _r, this)?;
    let target = pad_target(args)?;
    let fill_units = match args.get(1) {
        Some(v) if !v.is_undefined() => to_string_units_spec(rt, _r, *v)?,
        _ => vec![u16::from(b' ')],
    };
    let cur_len = units.len();
    if cur_len >= target || fill_units.is_empty() {
        return Ok(alloc_js_string_utf16(rt, &units));
    }
    let pad = build_padding(rt, target, cur_len, &fill_units)?;
    let mut out = Vec::with_capacity(units.len() + pad.len());
    out.extend_from_slice(&units);
    out.extend_from_slice(&pad);
    Ok(alloc_js_string_utf16(rt, &out))
}

fn push_split_part(
    rt: &mut Runtime,
    parts: &mut Vec<JsValue>,
    work: &mut usize,
    units: &[u16],
) -> Result<(), VmError> {
    rt.alloc_work_step(work)?;
    if (*work & 1023) == 0 {
        let extra = parts.len().saturating_mul(std::mem::size_of::<JsValue>());
        rt.ensure_heap_bytes(extra)?;
    }
    let v = alloc_js_string_utf16(rt, units);
    rt.push_root(v);
    parts.push(v);
    Ok(())
}

fn call_symbol_method_with_args(
    rt: &mut Runtime,
    realm: RealmId,
    receiver: JsValue,
    method: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let root = rt.roots.len();
    rt.push_root(receiver);
    rt.push_root(method);
    for &arg in args {
        rt.push_root(arg);
    }
    let res = rt.call_value(realm, method, receiver, args);
    rt.pop_roots(root);
    res
}

fn compile_pattern_regexp(
    rt: &mut Runtime,
    realm: RealmId,
    arg: JsValue,
    flags: &str,
) -> Result<JsValue, VmError> {
    let (pattern, source_units) = if arg.is_undefined() {
        (String::new(), Vec::new())
    } else {
        let v = crate::builtins::regexp::to_string_value(rt, realm, arg)?;
        let units =
            js_string_utf16(rt, v).unwrap_or_else(|| rt.format_value(v).encode_utf16().collect());
        (crate::regexp::escape_lone_surrogates(&units), units)
    };
    let obj = crate::builtins::regexp::alloc_regexp_with_source(
        rt,
        realm,
        &pattern,
        flags,
        &source_units,
    )?;
    Ok(JsValue::from_object(obj))
}

fn proto_split(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let string_val = require_this_string_value(rt, realm, this)?;
    let sep_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if let Some(method) = crate::builtins::regexp::get_symbol_method(
        rt,
        realm,
        sep_val,
        crate::arena::SymbolId::SPLIT,
    )? {
        let limit_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
        return call_symbol_method_with_args(rt, realm, sep_val, method, &[string_val, limit_val]);
    }
    let limit = split_limit(args);
    if limit == 0 {
        return Ok(JsValue::from_array(rt.heap.alloc_array(Vec::new())));
    }
    if sep_val.is_undefined() {
        return Ok(JsValue::from_array(rt.heap.alloc_array(vec![string_val])));
    }
    let s_units = string_units(rt, string_val);
    let sep_units = to_string_units_spec(rt, realm, sep_val)?;
    let root = rt.roots.len();
    let mut parts: Vec<JsValue> = Vec::new();
    let mut work = 0usize;
    if sep_units.is_empty() {
        for &unit in &s_units {
            if parts.len() >= limit {
                break;
            }
            if let Err(err) = push_split_part(rt, &mut parts, &mut work, &[unit]) {
                rt.pop_roots(root);
                return Err(err);
            }
        }
    } else {
        let mut cursor = 0usize;
        while parts.len() < limit {
            if let Some(pos) = find_units_from(&s_units, &sep_units, cursor) {
                if let Err(err) = push_split_part(rt, &mut parts, &mut work, &s_units[cursor..pos])
                {
                    rt.pop_roots(root);
                    return Err(err);
                }
                cursor = pos + sep_units.len();
            } else {
                if let Err(err) = push_split_part(rt, &mut parts, &mut work, &s_units[cursor..]) {
                    rt.pop_roots(root);
                    return Err(err);
                }
                break;
            }
        }
    }
    if let Err(err) = rt.gc_safepoint() {
        rt.pop_roots(root);
        return Err(err);
    }
    let arr = JsValue::from_array(rt.heap.alloc_array(parts));
    rt.pop_roots(root);
    Ok(arr)
}

fn proto_replace(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let search_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let repl_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let string_val = require_this_string_value(rt, realm, this)?;
    if let Some(method) = crate::builtins::regexp::get_symbol_method(
        rt,
        realm,
        search_val,
        crate::arena::SymbolId::REPLACE,
    )? {
        return call_symbol_method_with_args(
            rt,
            realm,
            search_val,
            method,
            &[string_val, repl_val],
        );
    }
    let repl_fn = repl_val.is_function().then_some(repl_val);
    let s_units = string_units(rt, string_val);
    let search_units = to_string_units_spec(rt, realm, search_val)?;
    if let Some(pos) = find_units_from(&s_units, &search_units, 0) {
        let end = pos + search_units.len();
        let repl_units = match repl_fn {
            Some(f) => invoke_string_replacer_units(rt, realm, f, &s_units, pos, end)?,
            None => {
                let repl_src = to_string_units_spec(rt, realm, repl_val)?;
                expand_string_replacement(rt, &repl_src, &s_units, pos, end)?
            }
        };
        let mut out = Vec::with_capacity(s_units.len().saturating_add(repl_units.len()));
        out.extend_from_slice(&s_units[..pos]);
        out.extend_from_slice(&repl_units);
        out.extend_from_slice(&s_units[end..]);
        ensure_string_output(rt, out.len().saturating_mul(2), "Invalid string length")?;
        return Ok(alloc_js_string_utf16(rt, &out));
    }
    Ok(alloc_js_string_utf16(rt, &s_units))
}

fn proto_replace_all(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let search_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let repl_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let string_val = require_this_string_value(rt, realm, this)?;
    if let Some(method) = crate::builtins::regexp::get_symbol_method(
        rt,
        realm,
        search_val,
        crate::arena::SymbolId::REPLACE,
    )? {
        if crate::builtins::regexp::is_regexp(rt, realm, search_val)?
            && !crate::builtins::regexp::flags_contains_g(rt, realm, search_val)?
        {
            return Err(VmError::TypeError(
                "String.prototype.replaceAll called with a non-global RegExp argument".into(),
            ));
        }
        return call_symbol_method_with_args(
            rt,
            realm,
            search_val,
            method,
            &[string_val, repl_val],
        );
    }
    let repl_fn = repl_val.is_function().then_some(repl_val);
    let s_units = string_units(rt, string_val);
    let search_units = to_string_units_spec(rt, realm, search_val)?;
    let fixed_repl = if repl_fn.is_none() {
        Some(to_string_units_spec(rt, realm, repl_val)?)
    } else {
        None
    };
    let mut out = Vec::with_capacity(s_units.len());
    let mut work = 0usize;
    if search_units.is_empty() {
        for pos in 0..=s_units.len() {
            rt.work_step(&mut work)?;
            if (work & 1023) == 0 {
                ensure_string_output(rt, out.len().saturating_mul(2), "Invalid string length")?;
            }
            let rep_units = match repl_fn {
                Some(f) => invoke_string_replacer_units(rt, realm, f, &s_units, pos, pos)?,
                None => expand_string_replacement(
                    rt,
                    fixed_repl.as_deref().unwrap_or(&[]),
                    &s_units,
                    pos,
                    pos,
                )?,
            };
            out.extend_from_slice(&rep_units);
            if pos < s_units.len() {
                out.push(s_units[pos]);
            }
        }
    } else {
        let mut cursor = 0usize;
        while let Some(pos) = find_units_from(&s_units, &search_units, cursor) {
            rt.work_step(&mut work)?;
            if (work & 1023) == 0 {
                ensure_string_output(rt, out.len().saturating_mul(2), "Invalid string length")?;
            }
            out.extend_from_slice(&s_units[cursor..pos]);
            let end = pos + search_units.len();
            let rep_units = match repl_fn {
                Some(f) => invoke_string_replacer_units(rt, realm, f, &s_units, pos, end)?,
                None => expand_string_replacement(
                    rt,
                    fixed_repl.as_deref().unwrap_or(&[]),
                    &s_units,
                    pos,
                    end,
                )?,
            };
            out.extend_from_slice(&rep_units);
            cursor = end;
        }
        out.extend_from_slice(&s_units[cursor..]);
    }
    ensure_string_output(rt, out.len().saturating_mul(2), "Invalid string length")?;
    Ok(alloc_js_string_utf16(rt, &out))
}

fn proto_match(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let string_val = require_this_string_value(rt, realm, this)?;
    let arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if let Some(method) =
        crate::builtins::regexp::get_symbol_method(rt, realm, arg, crate::arena::SymbolId::MATCH)?
    {
        return call_symbol_method_with_args(rt, realm, arg, method, &[string_val]);
    }
    let rx = compile_pattern_regexp(rt, realm, arg, "")?;
    let root = rt.roots.len();
    rt.push_root(rx);
    let out = (|| -> Result<JsValue, VmError> {
        let method = crate::builtins::regexp::get_symbol_method(
            rt,
            realm,
            rx,
            crate::arena::SymbolId::MATCH,
        )?
        .ok_or_else(|| {
            VmError::TypeError("RegExp.prototype[Symbol.match] is not a function".into())
        })?;
        call_symbol_method_with_args(rt, realm, rx, method, &[string_val])
    })();
    rt.pop_roots(root);
    out
}

fn proto_match_all(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let string_val = require_this_string_value(rt, realm, this)?;
    let arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if crate::builtins::regexp::is_regexp(rt, realm, arg)?
        && !crate::builtins::regexp::flags_contains_g(rt, realm, arg)?
    {
        return Err(VmError::TypeError(
            "String.prototype.matchAll called with a non-global RegExp argument".into(),
        ));
    }
    if let Some(method) = crate::builtins::regexp::get_symbol_method(
        rt,
        realm,
        arg,
        crate::arena::SymbolId::MATCH_ALL,
    )? {
        return call_symbol_method_with_args(rt, realm, arg, method, &[string_val]);
    }
    let rx = compile_pattern_regexp(rt, realm, arg, "g")?;
    let root = rt.roots.len();
    rt.push_root(rx);
    let out = (|| -> Result<JsValue, VmError> {
        let method = crate::builtins::regexp::get_symbol_method(
            rt,
            realm,
            rx,
            crate::arena::SymbolId::MATCH_ALL,
        )?
        .ok_or_else(|| {
            VmError::TypeError("RegExp.prototype[Symbol.matchAll] is not a function".into())
        })?;
        call_symbol_method_with_args(rt, realm, rx, method, &[string_val])
    })();
    rt.pop_roots(root);
    out
}

fn proto_search(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let string_val = require_this_string_value(rt, realm, this)?;
    let arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if let Some(method) =
        crate::builtins::regexp::get_symbol_method(rt, realm, arg, crate::arena::SymbolId::SEARCH)?
    {
        return call_symbol_method_with_args(rt, realm, arg, method, &[string_val]);
    }
    let rx = compile_pattern_regexp(rt, realm, arg, "")?;
    let root = rt.roots.len();
    rt.push_root(rx);
    let out = (|| -> Result<JsValue, VmError> {
        let method = crate::builtins::regexp::get_symbol_method(
            rt,
            realm,
            rx,
            crate::arena::SymbolId::SEARCH,
        )?
        .ok_or_else(|| {
            VmError::TypeError("RegExp.prototype[Symbol.search] is not a function".into())
        })?;
        call_symbol_method_with_args(rt, realm, rx, method, &[string_val])
    })();
    rt.pop_roots(root);
    out
}

fn proto_concat(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let mut out = require_this_string_units(rt, _r, this)?;
    let mut work = 0usize;
    for &a in args {
        rt.work_step(&mut work)?;
        out.extend_from_slice(&to_string_units_spec(rt, _r, a)?);
        if (work & 1023) == 0 {
            ensure_string_output(rt, out.len().saturating_mul(2), "Invalid string length")?;
        }
    }
    ensure_string_output(rt, out.len().saturating_mul(2), "Invalid string length")?;
    Ok(alloc_js_string_utf16(rt, &out))
}

fn proto_string_iterator(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let units = require_this_string_units(rt, realm, this)?;
    let root = rt.roots.len();
    let mut chars = Vec::new();
    let mut work = 0usize;
    let mut i = 0usize;
    while i < units.len() {
        if let Err(err) = rt.alloc_work_step(&mut work) {
            rt.pop_roots(root);
            return Err(err);
        }
        let (_, width) = next_code_point(&units, i);
        let v = alloc_js_string_utf16(rt, &units[i..i + width]);
        rt.push_root(v);
        chars.push(v);
        i += width;
    }
    let arr = rt.heap.alloc_array(chars);
    rt.pop_roots(root);
    let proto = rt.realms[realm.0 as usize].object_proto;
    let iter_obj = rt.heap.alloc_object(Some(proto));
    rt.heap
        .set_own_property(iter_obj, AtomId::VALUE, JsValue::from_array(arr));
    let idx_atom = rt.atoms.intern("__idx");
    rt.heap
        .set_own_property(iter_obj, idx_atom, JsValue::from_int32(0));
    define_method(rt, iter_obj, "next", str_iter_next);
    Ok(JsValue::from_object(iter_obj))
}

fn str_iter_next(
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
