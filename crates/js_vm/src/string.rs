use js_common::{encode_js_string, EncodedJsString};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsHeapString(pub EncodedJsString);

impl JsHeapString {
    pub fn from_utf8(s: &str) -> Self {
        Self(encode_js_string(s))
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
