#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EncodedJsString {
    Latin1(Box<[u8]>),
    Utf16(Box<[u16]>),
}

impl EncodedJsString {
    #[inline]
    pub fn len_utf16(&self) -> usize {
        match self {
            Self::Latin1(b) => b.len(),
            Self::Utf16(u) => u.len(),
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len_utf16() == 0
    }

    #[inline]
    pub fn code_unit_at(&self, index: usize) -> Option<u16> {
        match self {
            Self::Latin1(b) => b.get(index).map(|&c| u16::from(c)),
            Self::Utf16(u) => u.get(index).copied(),
        }
    }

    pub fn to_utf8_string(&self) -> String {
        match self {
            Self::Latin1(bytes) => {
                let mut out = String::with_capacity(bytes.len());
                for &b in bytes.iter() {
                    out.push(b as char);
                }
                out
            }
            Self::Utf16(units) => String::from_utf16_lossy(units),
        }
    }
}

pub fn encode_js_string(s: &str) -> EncodedJsString {
    if s.chars().all(|c| (c as u32) <= 0xFF) {
        let mut bytes = Vec::with_capacity(s.len());
        for c in s.chars() {
            bytes.push(c as u8);
        }
        EncodedJsString::Latin1(bytes.into_boxed_slice())
    } else {
        let units: Vec<u16> = s.encode_utf16().collect();
        EncodedJsString::Utf16(units.into_boxed_slice())
    }
}
