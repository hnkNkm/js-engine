use js_common::{encode_js_string, EncodedJsString};

use crate::value::JsValue;
use crate::vm::Runtime;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsHeapString(pub EncodedJsString);

impl JsHeapString {
    pub fn from_utf8(s: &str) -> Self {
        Self(encode_js_string(s))
    }

    pub fn from_utf16(units: &[u16]) -> Self {
        if units.iter().all(|&u| u <= 0xFF) {
            let bytes: Vec<u8> = units.iter().map(|&u| u as u8).collect();
            Self(EncodedJsString::Latin1(bytes.into_boxed_slice()))
        } else {
            Self(EncodedJsString::Utf16(units.into()))
        }
    }

    pub fn to_utf16_units(&self) -> Vec<u16> {
        match &self.0 {
            EncodedJsString::Latin1(bytes) => bytes.iter().map(|&b| u16::from(b)).collect(),
            EncodedJsString::Utf16(units) => units.to_vec(),
        }
    }

    pub fn eq_utf16_units(&self, units: &[u16]) -> bool {
        match &self.0 {
            EncodedJsString::Latin1(bytes) => {
                bytes.len() == units.len()
                    && bytes
                        .iter()
                        .zip(units.iter())
                        .all(|(&b, &u)| u16::from(b) == u)
            }
            EncodedJsString::Utf16(own) => &own[..] == units,
        }
    }

    #[inline]
    pub fn len_utf16(&self) -> usize {
        self.0.len_utf16()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[inline]
    pub fn is_latin1(&self) -> bool {
        matches!(self.0, EncodedJsString::Latin1(_))
    }

    #[inline]
    pub fn is_utf16(&self) -> bool {
        matches!(self.0, EncodedJsString::Utf16(_))
    }

    pub fn to_utf8_string(&self) -> String {
        self.0.to_utf8_string()
    }

    pub fn eq_str(&self, other: &str) -> bool {
        match &self.0 {
            EncodedJsString::Latin1(bytes) => {
                let mut bi = 0usize;
                for ch in other.chars() {
                    if bi >= bytes.len() || (ch as u32) > 0xFF || ch as u8 != bytes[bi] {
                        return false;
                    }
                    bi += 1;
                }
                bi == bytes.len()
            }
            EncodedJsString::Utf16(units) => {
                let mut ui = 0usize;
                for u in other.encode_utf16() {
                    if ui >= units.len() || units[ui] != u {
                        return false;
                    }
                    ui += 1;
                }
                ui == units.len()
            }
        }
    }
}

/// Reads any JS string value (inline, atom, or heap) as UTF-16 code units.
pub fn js_string_utf16(rt: &Runtime, val: JsValue) -> Option<Vec<u16>> {
    if !val.is_string() {
        return None;
    }
    if let Some((buf, len)) = val.as_inline_ascii_bytes() {
        return Some(buf[..len].iter().map(|&b| u16::from(b)).collect());
    }
    if let Some(atom) = val.as_atom_str() {
        if let Some(units) = rt.atoms.utf16_units(atom) {
            return Some(units.to_vec());
        }
        return Some(rt.atoms.get(atom).encode_utf16().collect());
    }
    if let Some(sid) = val.as_heap_str() {
        return Some(rt.heap.strings.get(sid.0).to_utf16_units());
    }
    None
}

/// Allocates a JS string value from exact UTF-16 code units, preserving lone
/// surrogates.
pub fn alloc_js_string_utf16(rt: &mut Runtime, units: &[u16]) -> JsValue {
    if units.is_empty() {
        return JsValue::EMPTY_STR;
    }
    if units.iter().all(|&u| u <= 0x7F) {
        let mut ascii = String::with_capacity(units.len());
        for &u in units {
            ascii.push(u as u8 as char);
        }
        if let Some(inline) = JsValue::try_from_inline_ascii(&ascii) {
            return inline;
        }
    }
    let _ = rt.gc_safepoint();
    let id = rt.heap.alloc_string(JsHeapString::from_utf16(units));
    JsValue::from_heap_str(id)
}
