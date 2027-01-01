use crate::arena::RealmId;
use crate::embedder::VmError;
use crate::value::JsValue;
use crate::vm::Runtime;

pub fn install(rt: &mut Runtime, realm: RealmId) {
    rt.define_global_fn(realm, "encodeURIComponent", encode_uri_component);
    rt.define_global_fn(realm, "decodeURIComponent", decode_uri_component);
    rt.define_global_fn(realm, "encodeURI", encode_uri);
    rt.define_global_fn(realm, "decodeURI", decode_uri);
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
