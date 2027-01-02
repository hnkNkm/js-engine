use crate::arena::RealmId;
use crate::embedder::VmError;
use crate::string::alloc_js_string_utf16;
use crate::value::JsValue;
use crate::vm::Runtime;

pub fn install(rt: &mut Runtime, realm: RealmId) {
    rt.define_global_fn(realm, "encodeURIComponent", encode_uri_component);
    rt.define_global_fn(realm, "decodeURIComponent", decode_uri_component);
    rt.define_global_fn(realm, "encodeURI", encode_uri);
    rt.define_global_fn(realm, "decodeURI", decode_uri);
    rt.define_global_fn(realm, "escape", global_escape);
    rt.define_global_fn(realm, "unescape", global_unescape);
}

fn is_uri_unreserved(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
        )
}

fn is_uri_reserved_or_hash(b: u8) -> bool {
    matches!(
        b,
        b';' | b'/' | b'?' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' | b',' | b'#'
    )
}

fn percent_encode(input: &str, allow_reserved: bool) -> String {
    const HEX: &[u8] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if is_uri_unreserved(b) || (allow_reserved && is_uri_reserved_or_hash(b)) {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str, preserve_reserved: bool) -> Result<String, VmError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(VmError::UriError("URI malformed".into()));
            }
            let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) else {
                return Err(VmError::UriError("URI malformed".into()));
            };
            let decoded = (hi << 4) | lo;
            if preserve_reserved && is_uri_reserved_or_hash(decoded) {
                out.extend_from_slice(&bytes[i..i + 3]);
            } else {
                out.push(decoded);
            }
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| VmError::UriError("URI malformed".into()))
}

fn encode_uri_component(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let s = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_else(|| "undefined".into());
    Ok(rt.alloc_string_value(&percent_encode(&s, false)))
}

fn decode_uri_component(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let s = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_else(|| "undefined".into());
    let decoded = percent_decode(&s, false)?;
    Ok(rt.alloc_string_value(&decoded))
}

fn encode_uri(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let s = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_else(|| "undefined".into());
    Ok(rt.alloc_string_value(&percent_encode(&s, true)))
}

fn decode_uri(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let s = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_else(|| "undefined".into());
    let decoded = percent_decode(&s, true)?;
    Ok(rt.alloc_string_value(&decoded))
}

fn is_escape_unescaped(unit: u16) -> bool {
    matches!(
        unit,
        0x41..=0x5A
            | 0x61..=0x7A
            | 0x30..=0x39
            | 0x40
            | 0x2A
            | 0x5F
            | 0x2B
            | 0x2D
            | 0x2E
            | 0x2F
    )
}

/// Annex B `escape` (B.2.1.1): operates on UTF-16 code units so lone
/// surrogates are preserved as `%uXXXX`.
fn global_escape(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let units = rt.value_to_js_string_units(realm, arg)?;
    const HEX: &[u8] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(units.len());
    for &unit in &units {
        if is_escape_unescaped(unit) {
            out.push(unit as u8 as char);
        } else if unit < 0x100 {
            out.push('%');
            out.push(HEX[((unit >> 4) & 0xF) as usize] as char);
            out.push(HEX[(unit & 0xF) as usize] as char);
        } else {
            out.push_str("%u");
            out.push(HEX[((unit >> 12) & 0xF) as usize] as char);
            out.push(HEX[((unit >> 8) & 0xF) as usize] as char);
            out.push(HEX[((unit >> 4) & 0xF) as usize] as char);
            out.push(HEX[(unit & 0xF) as usize] as char);
        }
    }
    Ok(rt.alloc_string_value(&out))
}

/// Annex B `unescape` (B.2.1.2): decodes `%XX` and `%uXXXX`, leaving any
/// malformed escape sequence untouched.
fn global_unescape(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let units = rt.value_to_js_string_units(realm, arg)?;
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0usize;
    while i < units.len() {
        let unit = units[i];
        if unit == b'%' as u16 {
            if i + 2 < units.len() {
                if let (Some(hi), Some(lo)) =
                    (hex_unit_val(units[i + 1]), hex_unit_val(units[i + 2]))
                {
                    out.push(u16::from((hi << 4) | lo));
                    i += 3;
                    continue;
                }
            }
            if i + 5 < units.len() && units[i + 1] == b'u' as u16 {
                let mut value = 0u16;
                let mut ok = true;
                for &d in &units[i + 2..i + 6] {
                    if let Some(v) = hex_unit_val(d) {
                        value = (value << 4) | u16::from(v);
                    } else {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    out.push(value);
                    i += 6;
                    continue;
                }
            }
        }
        out.push(unit);
        i += 1;
    }
    Ok(alloc_js_string_utf16(rt, &out))
}

fn hex_unit_val(unit: u16) -> Option<u8> {
    match unit {
        0x30..=0x39 => Some((unit - 0x30) as u8),
        0x41..=0x46 => Some((unit - 0x41 + 10) as u8),
        0x61..=0x66 => Some((unit - 0x61 + 10) as u8),
        _ => None,
    }
}
