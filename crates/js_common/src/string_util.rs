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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latin1_strings_use_latin1_encoding() {
        let encoded = encode_js_string("éÿ");
        match &encoded {
            EncodedJsString::Latin1(bytes) => assert_eq!(&bytes[..], &[0xE9, 0xFF]),
            other => panic!("expected Latin1, got {other:?}"),
        }
        assert_eq!(encoded.len_utf16(), 2);
        assert!(!encoded.is_empty());
        assert_eq!(encoded.code_unit_at(0), Some(0xE9));
        assert_eq!(encoded.code_unit_at(1), Some(0xFF));
        assert_eq!(encoded.code_unit_at(2), None);
        assert_eq!(encoded.to_utf8_string(), "éÿ");
    }

    #[test]
    fn non_latin1_bmp_strings_use_utf16() {
        let encoded = encode_js_string("Ā");
        match &encoded {
            EncodedJsString::Utf16(units) => assert_eq!(&units[..], &[0x0100]),
            other => panic!("expected Utf16, got {other:?}"),
        }
        assert_eq!(encoded.len_utf16(), 1);
        assert_eq!(encoded.code_unit_at(0), Some(0x0100));
        assert_eq!(encoded.to_utf8_string(), "Ā");
    }

    #[test]
    fn astral_characters_use_utf16_surrogate_pairs() {
        let encoded = encode_js_string("😀");
        match &encoded {
            EncodedJsString::Utf16(units) => assert_eq!(&units[..], &[0xD83D, 0xDE00]),
            other => panic!("expected Utf16, got {other:?}"),
        }
        assert_eq!(encoded.len_utf16(), 2);
        assert_eq!(encoded.code_unit_at(0), Some(0xD83D));
        assert_eq!(encoded.code_unit_at(1), Some(0xDE00));
        assert_eq!(encoded.code_unit_at(2), None);
        assert_eq!(encoded.to_utf8_string(), "😀");
    }

    #[test]
    fn empty_string_is_empty_latin1() {
        let encoded = encode_js_string("");
        assert!(matches!(encoded, EncodedJsString::Latin1(_)));
        assert_eq!(encoded.len_utf16(), 0);
        assert!(encoded.is_empty());
        assert_eq!(encoded.code_unit_at(0), None);
        assert_eq!(encoded.to_utf8_string(), "");
    }
}
