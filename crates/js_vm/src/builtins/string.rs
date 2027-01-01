use js_common::AtomId;

use crate::arena::RealmId;
use crate::builtins::define_method;
use crate::embedder::VmError;
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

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
    define_method(rt, str_proto, "repeat", proto_repeat);
    define_method(rt, str_proto, "padStart", proto_pad_start);
    define_method(rt, str_proto, "padEnd", proto_pad_end);
    define_method(rt, str_proto, "split", proto_split);
    define_method(rt, str_proto, "replace", proto_replace);
    define_method(rt, str_proto, "replaceAll", proto_replace_all);
    define_method(rt, str_proto, "match", proto_match);
    define_method(rt, str_proto, "search", proto_search);
    define_method(rt, str_proto, "concat", proto_concat);
    define_method(rt, str_proto, "toString", proto_to_string);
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
    define_method(rt, backing, "raw", static_raw);

    let name = rt.atoms.intern("String");
    rt.set_global(realm, name, ctor_val);
}

fn ctor_string(rt: &mut Runtime, realm: RealmId, _t: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let Some(&first) = args.first() else {
        return Ok(JsValue::EMPTY_STR);
    };
    let prim = if first.is_object() {
        rt.to_primitive(realm, first, "string")?
    } else {
        first
    };
    let s = rt.format_value(prim);
    Ok(rt.alloc_string_value(&s))
}

fn static_from_char_code(
    rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let mut units = Vec::with_capacity(args.len());
    for &a in args {
        let code = (a.to_number_lossy() as i32 as u32) & 0xFFFF;
        units.push(code as u16);
    }
    let s = String::from_utf16_lossy(&units);
    Ok(rt.alloc_string_value(&s))
}

fn static_raw(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let tpl = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if tpl.is_nullish() {
        return Err(VmError::TypeError("Cannot convert undefined or null to object".into()));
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
        return Err(VmError::TypeError("Cannot convert undefined or null to object".into()));
    }
    let mut out = String::new();
    let subs = if args.len() > 1 { &args[1..] } else { &[] };
    if let Some(raw_arr) = raw_val.as_array() {
        let elems = rt.heap.arrays.get(raw_arr.0).elements.clone();
        let len = elems.len();
        for (i, el) in elems.into_iter().enumerate() {
            out.push_str(&rt.format_value(el));
            if i + 1 < len {
                if let Some(&sub) = subs.get(i) {
                    out.push_str(&rt.format_value(sub));
                }
            }
        }
    } else if let Some(raw_obj) = raw_val.as_object() {
        let len_val = rt.get_object_prop_with_getter(realm, raw_obj, AtomId::LENGTH.into())?;
        let len = len_val.to_number_lossy().max(0.0) as usize;
        for i in 0..len {
            let k_atom = rt.atoms.intern(&i.to_string());
            let el = rt.get_object_prop_with_getter(realm, raw_obj, k_atom.into())?;
            out.push_str(&rt.format_value(el));
            if i + 1 < len {
                if let Some(&sub) = subs.get(i) {
                    out.push_str(&rt.format_value(sub));
                }
            }
        }
    } else if raw_val.is_string() {
        let s = rt.format_value(raw_val);
        let chars: Vec<char> = s.chars().collect();
        let len = chars.len();
        for (i, ch) in chars.into_iter().enumerate() {
            out.push(ch);
            if i + 1 < len {
                if let Some(&sub) = subs.get(i) {
                    out.push_str(&rt.format_value(sub));
                }
            }
        }
    }
    Ok(rt.alloc_string_value(&out))
}

fn proto_to_string(rt: &mut Runtime, _r: RealmId, this: JsValue, _args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    Ok(rt.alloc_string_value(&s))
}

fn proto_char_at(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    let idx = args.first().map(|v| v.to_number_lossy() as isize).unwrap_or(0);
    if idx < 0 {
        return Ok(JsValue::EMPTY_STR);
    }
    let units: Vec<u16> = s.encode_utf16().collect();
    if (idx as usize) >= units.len() {
        return Ok(JsValue::EMPTY_STR);
    }
    let out = String::from_utf16_lossy(&units[idx as usize..idx as usize + 1]);
    Ok(rt.alloc_string_value(&out))
}

fn proto_char_code_at(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    let idx = args.first().map(|v| v.to_number_lossy() as isize).unwrap_or(0);
    if idx < 0 {
        return Ok(JsValue::NAN);
    }
    let units: Vec<u16> = s.encode_utf16().collect();
    match units.get(idx as usize) {
        Some(&u) => Ok(JsValue::from_int32(u as i32)),
        None => Ok(JsValue::NAN),
    }
}

fn proto_code_point_at(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    let idx = args.first().map(|v| v.to_number_lossy() as isize).unwrap_or(0);
    if idx < 0 {
        return Ok(JsValue::UNDEFINED);
    }
    let mut u16_pos = 0usize;
    for ch in s.chars() {
        if u16_pos == idx as usize {
            return Ok(JsValue::from_int32(ch as i32));
        }
        u16_pos += ch.len_utf16();
    }
    Ok(JsValue::UNDEFINED)
}

fn proto_at(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    let units: Vec<u16> = s.encode_utf16().collect();
    let len = units.len() as i64;
    let raw = args.first().map(|v| v.to_number_lossy() as i64).unwrap_or(0);
    let idx = if raw < 0 { len + raw } else { raw };
    if idx < 0 || idx >= len {
        Ok(JsValue::UNDEFINED)
    } else {
        let out = String::from_utf16_lossy(&units[idx as usize..idx as usize + 1]);
        Ok(rt.alloc_string_value(&out))
    }
}

fn clamp_u16_idx(idx: i64, len: usize) -> usize {
    if idx < 0 {
        (len as i64 + idx).max(0) as usize
    } else {
        (idx as usize).min(len)
    }
}

fn proto_slice(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    let units: Vec<u16> = s.encode_utf16().collect();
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
    let out = if start < end {
        String::from_utf16_lossy(&units[start..end])
    } else {
        String::new()
    };
    Ok(rt.alloc_string_value(&out))
}

fn proto_substring(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    let units: Vec<u16> = s.encode_utf16().collect();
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
    let out = String::from_utf16_lossy(&units[start..end]);
    Ok(rt.alloc_string_value(&out))
}

fn proto_index_of(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let hay = rt.format_value(this);
    let needle = args.first().map(|&v| rt.format_value(v)).unwrap_or_default();
    let from = args
        .get(1)
        .map(|v| v.to_number_lossy().max(0.0) as usize)
        .unwrap_or(0);
    let hay_units: Vec<u16> = hay.encode_utf16().collect();
    let needle_units: Vec<u16> = needle.encode_utf16().collect();
    if needle_units.is_empty() {
        return Ok(JsValue::from_int32(from.min(hay_units.len()) as i32));
    }
    if from > hay_units.len() || needle_units.len() > hay_units.len() {
        return Ok(JsValue::from_int32(-1));
    }
    for i in from..=(hay_units.len() - needle_units.len()) {
        if hay_units[i..i + needle_units.len()] == needle_units[..] {
            return Ok(JsValue::from_int32(i as i32));
        }
    }
    Ok(JsValue::from_int32(-1))
}

fn proto_last_index_of(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let hay = rt.format_value(this);
    let needle = args.first().map(|&v| rt.format_value(v)).unwrap_or_default();
    let hay_units: Vec<u16> = hay.encode_utf16().collect();
    let needle_units: Vec<u16> = needle.encode_utf16().collect();
    if needle_units.is_empty() {
        return Ok(JsValue::from_int32(hay_units.len() as i32));
    }
    if needle_units.len() > hay_units.len() {
        return Ok(JsValue::from_int32(-1));
    }
    for i in (0..=(hay_units.len() - needle_units.len())).rev() {
        if hay_units[i..i + needle_units.len()] == needle_units[..] {
            return Ok(JsValue::from_int32(i as i32));
        }
    }
    Ok(JsValue::from_int32(-1))
}

fn proto_includes(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let hay = rt.format_value(this);
    let needle = args.first().map(|&v| rt.format_value(v)).unwrap_or_default();
    Ok(JsValue::from_bool(hay.contains(&needle)))
}

fn proto_starts_with(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let hay = rt.format_value(this);
    let needle = args.first().map(|&v| rt.format_value(v)).unwrap_or_default();
    Ok(JsValue::from_bool(hay.starts_with(&needle)))
}

fn proto_ends_with(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let hay = rt.format_value(this);
    let needle = args.first().map(|&v| rt.format_value(v)).unwrap_or_default();
    Ok(JsValue::from_bool(hay.ends_with(&needle)))
}

fn proto_trim(rt: &mut Runtime, _r: RealmId, this: JsValue, _args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    Ok(rt.alloc_string_value(s.trim()))
}

fn proto_trim_start(rt: &mut Runtime, _r: RealmId, this: JsValue, _args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    Ok(rt.alloc_string_value(s.trim_start()))
}

fn proto_trim_end(rt: &mut Runtime, _r: RealmId, this: JsValue, _args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    Ok(rt.alloc_string_value(s.trim_end()))
}

fn proto_to_lower(rt: &mut Runtime, _r: RealmId, this: JsValue, _args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this).to_lowercase();
    Ok(rt.alloc_string_value(&s))
}

fn proto_to_upper(rt: &mut Runtime, _r: RealmId, this: JsValue, _args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this).to_uppercase();
    Ok(rt.alloc_string_value(&s))
}

fn proto_repeat(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    let n = args.first().map(|v| v.to_number_lossy()).unwrap_or(0.0);
    if !n.is_finite() || n < 0.0 {
        return Err(VmError::RangeError("invalid repeat count".into()));
    }
    let out = s.repeat(n as usize);
    Ok(rt.alloc_string_value(&out))
}

fn proto_pad_start(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    let target = args.first().map(|v| v.to_number_lossy().max(0.0) as usize).unwrap_or(0);
    let fill = args
        .get(1)
        .filter(|v| !v.is_undefined())
        .map(|&v| rt.format_value(v))
        .unwrap_or_else(|| " ".into());
    let cur_len = s.encode_utf16().count();
    if cur_len >= target || fill.is_empty() {
        return Ok(rt.alloc_string_value(&s));
    }
    let pad_needed = target - cur_len;
    let fill_units: Vec<u16> = fill.encode_utf16().collect();
    let mut pad = Vec::with_capacity(pad_needed);
    while pad.len() < pad_needed {
        for &u in &fill_units {
            if pad.len() >= pad_needed {
                break;
            }
            pad.push(u);
        }
    }
    let mut out = String::from_utf16_lossy(&pad);
    out.push_str(&s);
    Ok(rt.alloc_string_value(&out))
}

fn proto_pad_end(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    let target = args.first().map(|v| v.to_number_lossy().max(0.0) as usize).unwrap_or(0);
    let fill = args
        .get(1)
        .filter(|v| !v.is_undefined())
        .map(|&v| rt.format_value(v))
        .unwrap_or_else(|| " ".into());
    let cur_len = s.encode_utf16().count();
    if cur_len >= target || fill.is_empty() {
        return Ok(rt.alloc_string_value(&s));
    }
    let pad_needed = target - cur_len;
    let fill_units: Vec<u16> = fill.encode_utf16().collect();
    let mut pad = Vec::with_capacity(pad_needed);
    while pad.len() < pad_needed {
        for &u in &fill_units {
            if pad.len() >= pad_needed {
                break;
            }
            pad.push(u);
        }
    }
    let mut out = s;
    out.push_str(&String::from_utf16_lossy(&pad));
    Ok(rt.alloc_string_value(&out))
}

fn proto_split(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    let mut parts = Vec::new();
    if let Some(sep_val) = args.first().copied() {
        if let Some((_, re)) = crate::builtins::regexp::get_compiled_regexp(rt, sep_val) {
            let mut cursor_b = 0usize;
            while cursor_b <= s.len() {
                let start_u16 = s[..cursor_b].encode_utf16().count();
                let Some(groups) = re.exec(&s, start_u16) else {
                    parts.push(rt.alloc_string_value(&s[cursor_b..]));
                    break;
                };
                let (sb, eb) = groups[0].unwrap();
                parts.push(rt.alloc_string_value(&s[cursor_b..sb]));
                if eb == cursor_b {
                    if let Some(ch) = s[cursor_b..].chars().next() {
                        cursor_b += ch.len_utf8();
                    } else {
                        break;
                    }
                } else {
                    cursor_b = eb;
                }
            }
            let _ = rt.gc_safepoint();
            return Ok(JsValue::from_array(rt.heap.alloc_array(parts)));
        }
    }
    match args.first().copied() {
        None => parts.push(rt.alloc_string_value(&s)),
        Some(v) if v.is_undefined() => parts.push(rt.alloc_string_value(&s)),
        Some(sep_val) => {
            let sep = rt.format_value(sep_val);
            if sep.is_empty() {
                for ch in s.chars() {
                    let mut buf = [0u8; 4];
                    parts.push(rt.alloc_string_value(ch.encode_utf8(&mut buf)));
                }
            } else {
                for piece in s.split(&sep) {
                    parts.push(rt.alloc_string_value(piece));
                }
            }
        }
    }
    rt.gc_safepoint()?;
    Ok(JsValue::from_array(rt.heap.alloc_array(parts)))
}

fn proto_replace(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    let search_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let repl = args.get(1).map(|&v| rt.format_value(v)).unwrap_or_default();
    if let Some((_, re)) = crate::builtins::regexp::get_compiled_regexp(rt, search_val) {
        if !re.global {
            let Some(groups) = re.exec(&s, 0) else {
                return Ok(rt.alloc_string_value(&s));
            };
            let (sb, eb) = groups[0].unwrap();
            let mut out = String::with_capacity(s.len());
            out.push_str(&s[..sb]);
            out.push_str(&repl);
            out.push_str(&s[eb..]);
            return Ok(rt.alloc_string_value(&out));
        }
        return Ok(rt.alloc_string_value(&regex_replace_all(&s, &re, &repl)));
    }
    let search = rt.format_value(search_val);
    let out = s.replacen(&search, &repl, 1);
    Ok(rt.alloc_string_value(&out))
}

fn proto_replace_all(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    let search_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let repl = args.get(1).map(|&v| rt.format_value(v)).unwrap_or_default();
    if let Some((_, re)) = crate::builtins::regexp::get_compiled_regexp(rt, search_val) {
        return Ok(rt.alloc_string_value(&regex_replace_all(&s, &re, &repl)));
    }
    let search = rt.format_value(search_val);
    let out = s.replace(&search, &repl);
    Ok(rt.alloc_string_value(&out))
}

fn regex_replace_all(s: &str, re: &crate::regexp::CompiledRegExp, repl: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut cursor_b = 0usize;
    while cursor_b <= s.len() {
        let start_u16 = s[..cursor_b].encode_utf16().count();
        let Some(groups) = re.exec(s, start_u16) else {
            out.push_str(&s[cursor_b..]);
            break;
        };
        let (sb, eb) = groups[0].unwrap();
        out.push_str(&s[cursor_b..sb]);
        out.push_str(repl);
        if eb == sb {
            if let Some(ch) = s[sb..].chars().next() {
                out.push(ch);
                cursor_b = sb + ch.len_utf8();
            } else {
                break;
            }
        } else {
            cursor_b = eb;
        }
    }
    out
}

fn proto_match(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    let arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let re = if let Some((_, compiled)) = crate::builtins::regexp::get_compiled_regexp(rt, arg) {
        compiled
    } else {
        let pat = rt.format_value(arg);
        crate::regexp::CompiledRegExp::compile(&pat, "").map_err(VmError::SyntaxError)?
    };
    if re.global {
        let mut matches = Vec::new();
        let mut cursor_b = 0usize;
        while cursor_b <= s.len() {
            let start_u16 = s[..cursor_b].encode_utf16().count();
            let Some(groups) = re.exec(&s, start_u16) else {
                break;
            };
            let (sb, eb) = groups[0].unwrap();
            matches.push(rt.alloc_string_value(&s[sb..eb]));
            if eb == sb {
                if let Some(ch) = s[sb..].chars().next() {
                    cursor_b = sb + ch.len_utf8();
                } else {
                    break;
                }
            } else {
                cursor_b = eb;
            }
        }
        if matches.is_empty() {
            return Ok(JsValue::NULL);
        }
        let _ = rt.gc_safepoint();
        return Ok(JsValue::from_array(rt.heap.alloc_array(matches)));
    }
    match re.exec(&s, 0) {
        Some(groups) => {
            let root = rt.push_root(this);
            let mut vals = Vec::with_capacity(groups.len());
            for g in &groups {
                match g {
                    Some((sb, eb)) => {
                        let v = rt.alloc_string_value(&s[*sb..*eb]);
                        rt.push_root(v);
                        vals.push(v);
                    }
                    None => vals.push(JsValue::UNDEFINED),
                }
            }
            let _ = rt.gc_safepoint();
            let arr_id = rt.heap.alloc_array(vals);
            let arr_val = JsValue::from_array(arr_id);
            rt.push_root(arr_val);
            let idx_u16 = groups[0]
                .map(|(sb, _)| s[..sb].encode_utf16().count() as i32)
                .unwrap_or(0);
            let input_val = rt.alloc_string_value(&s);
            let backing = rt.heap.ensure_array_backing_object(arr_id);
            let idx_atom = rt.atoms.intern("index");
            let input_atom = rt.atoms.intern("input");
            rt.heap
                .set_own_property(backing, idx_atom, JsValue::from_int32(idx_u16));
            rt.heap.set_own_property(backing, input_atom, input_val);
            rt.pop_roots(root);
            Ok(arr_val)
        }
        None => Ok(JsValue::NULL),
    }
}

fn proto_search(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    let arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let re = if let Some((_, compiled)) = crate::builtins::regexp::get_compiled_regexp(rt, arg) {
        compiled
    } else {
        let pat = rt.format_value(arg);
        crate::regexp::CompiledRegExp::compile(&pat, "").map_err(VmError::SyntaxError)?
    };
    match re.exec(&s, 0) {
        Some(groups) => {
            let (sb, _) = groups[0].unwrap();
            let u16_pos = s[..sb].encode_utf16().count();
            Ok(JsValue::from_int32(u16_pos as i32))
        }
        None => Ok(JsValue::from_int32(-1)),
    }
}

fn proto_concat(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let mut out = rt.format_value(this);
    for &a in args {
        out.push_str(&rt.format_value(a));
    }
    Ok(rt.alloc_string_value(&out))
}

fn proto_string_iterator(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let s = rt.format_value(this);
    let mut chars = Vec::new();
    for ch in s.chars() {
        let mut buf = [0u8; 4];
        chars.push(rt.alloc_string_value(ch.encode_utf8(&mut buf)));
    }
    let arr = rt.heap.alloc_array(chars);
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
        return Err(VmError::TypeError("iterator.next called on non-object".into()));
    };
    let arr_val = rt.heap.get_property(iter_id, AtomId::VALUE);
    let idx_atom = rt.atoms.intern("__idx");
    let idx = rt.heap.get_property(iter_id, idx_atom).as_int32().unwrap_or(0) as usize;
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
    rt.heap.set_own_property(res, AtomId::VALUE, JsValue::UNDEFINED);
    rt.heap.set_own_property(res, AtomId::DONE, JsValue::TRUE);
    Ok(JsValue::from_object(res))
}
