use js_common::AtomId;

use crate::arena::{
    AccessorId, ArrayId, BigIntId, FunctionId, HostObjectId, NativeFnId, ObjectId, StringId,
    SymbolId,
};

/// 64-bit NaN-boxed JavaScript value.
///
/// Layout:
/// - Regular `f64`: any bit pattern where `(bits & TAG_PREFIX) != TAG_PREFIX`.
///   All `f64::NAN` values are canonicalized to `CANONICAL_NAN` (`0x7FF8_0000_0000_0000`).
/// - Inline ASCII SSO string (1..=6 bytes):
///   `[1111111111111][len: 3 bits (1..=6)][bytes[0..6]: 48 bits]`
/// - Tagged value (`len == 0`):
///   `[1111111111111][000][sub_tag: 16 bits][payload: 32 bits]`
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct JsValue(u64);

const CANONICAL_NAN: u64 = 0x7FF8_0000_0000_0000;
const TAG_PREFIX: u64 = 0xFFF8_0000_0000_0000;
const SSO_LEN_SHIFT: u32 = 48;
const SSO_LEN_MASK: u64 = 0x7;
const SUBTAG_SHIFT: u32 = 32;
const SUBTAG_MASK: u64 = 0xFFFF;
const PAYLOAD_MASK: u64 = 0xFFFF_FFFF;

const TAG_UNDEFINED: u16 = 0x0001;
const TAG_NULL: u16 = 0x0002;
const TAG_BOOL: u16 = 0x0003;
const TAG_TDZ: u16 = 0x0004;
const TAG_EMPTY_STR: u16 = 0x0005;
const TAG_ACCESSOR: u16 = 0x0006;
const TAG_INT32: u16 = 0x0010;
const TAG_ATOM_STR: u16 = 0x0020;
const TAG_HEAP_STR: u16 = 0x0021;
const TAG_OBJECT: u16 = 0x0030;
const TAG_ARRAY: u16 = 0x0031;
const TAG_FUNCTION: u16 = 0x0032;
const TAG_NATIVE_FN: u16 = 0x0033;
const TAG_HOST_OBJ: u16 = 0x0034;
const TAG_SYMBOL: u16 = 0x0035;
const TAG_BIGINT: u16 = 0x0037;

impl JsValue {
    pub const UNDEFINED: Self = Self::tagged(TAG_UNDEFINED, 0);
    pub const NULL: Self = Self::tagged(TAG_NULL, 0);
    pub const TRUE: Self = Self::tagged(TAG_BOOL, 1);
    pub const FALSE: Self = Self::tagged(TAG_BOOL, 0);
    pub const TDZ: Self = Self::tagged(TAG_TDZ, 0);
    pub const EMPTY_STR: Self = Self::tagged(TAG_EMPTY_STR, 0);
    pub const NAN: Self = Self(CANONICAL_NAN);

    #[inline]
    const fn tagged(subtag: u16, payload: u32) -> Self {
        Self(TAG_PREFIX | ((subtag as u64) << SUBTAG_SHIFT) | (payload as u64))
    }

    #[inline]
    pub const fn raw_bits(self) -> u64 {
        self.0
    }

    #[inline]
    pub const fn is_tagged(self) -> bool {
        (self.0 & TAG_PREFIX) == TAG_PREFIX
    }

    #[inline]
    pub const fn is_double(self) -> bool {
        !self.is_tagged()
    }

    #[inline]
    const fn sso_len(self) -> usize {
        if !self.is_tagged() {
            return 0;
        }
        ((self.0 >> SSO_LEN_SHIFT) & SSO_LEN_MASK) as usize
    }

    #[inline]
    const fn subtag(self) -> u16 {
        if !self.is_tagged() || self.sso_len() != 0 {
            return 0;
        }
        ((self.0 >> SUBTAG_SHIFT) & SUBTAG_MASK) as u16
    }

    #[inline]
    const fn payload(self) -> u32 {
        (self.0 & PAYLOAD_MASK) as u32
    }

    #[inline]
    pub const fn from_bool(b: bool) -> Self {
        if b {
            Self::TRUE
        } else {
            Self::FALSE
        }
    }

    #[inline]
    pub const fn from_int32(i: i32) -> Self {
        Self::tagged(TAG_INT32, i as u32)
    }

    #[inline]
    pub fn from_f64(f: f64) -> Self {
        if f.is_nan() {
            Self::NAN
        } else {
            Self(f.to_bits())
        }
    }

    #[inline]
    pub fn from_number(f: f64) -> Self {
        if f.is_nan() {
            return Self::NAN;
        }
        // Preserve -0.0 as double.
        if f == 0.0 && f.is_sign_negative() {
            return Self(f.to_bits());
        }
        let i = f as i32;
        if (i as f64) == f {
            Self::from_int32(i)
        } else {
            Self(f.to_bits())
        }
    }

    #[inline]
    pub fn try_from_inline_ascii(s: &str) -> Option<Self> {
        let bytes = s.as_bytes();
        if bytes.is_empty() {
            return Some(Self::EMPTY_STR);
        }
        if bytes.len() > 6 || !bytes.is_ascii() {
            return None;
        }
        let mut packed = 0u64;
        for (i, &b) in bytes.iter().enumerate() {
            packed |= (b as u64) << (i * 8);
        }
        Some(Self(
            TAG_PREFIX | ((bytes.len() as u64) << SSO_LEN_SHIFT) | packed,
        ))
    }

    #[inline]
    pub const fn from_atom_str(id: AtomId) -> Self {
        Self::tagged(TAG_ATOM_STR, id.0)
    }

    #[inline]
    pub const fn from_heap_str(id: StringId) -> Self {
        Self::tagged(TAG_HEAP_STR, id.0)
    }

    #[inline]
    pub const fn from_object(id: ObjectId) -> Self {
        Self::tagged(TAG_OBJECT, id.0)
    }

    #[inline]
    pub const fn from_array(id: ArrayId) -> Self {
        Self::tagged(TAG_ARRAY, id.0)
    }

    #[inline]
    pub const fn from_function(id: FunctionId) -> Self {
        Self::tagged(TAG_FUNCTION, id.0)
    }

    #[inline]
    pub const fn from_native_fn(id: NativeFnId) -> Self {
        Self::tagged(TAG_NATIVE_FN, id.0)
    }

    #[inline]
    pub const fn from_host_object(id: HostObjectId) -> Self {
        Self::tagged(TAG_HOST_OBJ, id.0)
    }

    #[inline]
    pub const fn from_symbol(id: SymbolId) -> Self {
        Self::tagged(TAG_SYMBOL, id.0)
    }

    #[inline]
    pub const fn from_accessor(id: AccessorId) -> Self {
        Self::tagged(TAG_ACCESSOR, id.0)
    }

    #[inline]
    pub const fn from_bigint(id: BigIntId) -> Self {
        Self::tagged(TAG_BIGINT, id.0)
    }

    #[inline]
    pub const fn is_undefined(self) -> bool {
        self.0 == Self::UNDEFINED.0
    }

    #[inline]
    pub const fn is_null(self) -> bool {
        self.0 == Self::NULL.0
    }

    #[inline]
    pub const fn is_nullish(self) -> bool {
        self.is_undefined() || self.is_null()
    }

    #[inline]
    pub const fn is_tdz(self) -> bool {
        self.0 == Self::TDZ.0
    }

    #[inline]
    pub const fn is_bool(self) -> bool {
        self.subtag() == TAG_BOOL
    }

    #[inline]
    pub const fn is_int32(self) -> bool {
        self.subtag() == TAG_INT32
    }

    #[inline]
    pub const fn is_number(self) -> bool {
        self.is_double() || self.is_int32()
    }

    #[inline]
    pub const fn is_inline_str(self) -> bool {
        self.sso_len() != 0
    }

    #[inline]
    pub const fn is_empty_str(self) -> bool {
        self.0 == Self::EMPTY_STR.0
    }

    #[inline]
    pub const fn is_atom_str(self) -> bool {
        self.subtag() == TAG_ATOM_STR
    }

    #[inline]
    pub const fn is_heap_str(self) -> bool {
        self.subtag() == TAG_HEAP_STR
    }

    #[inline]
    pub const fn is_string(self) -> bool {
        self.is_empty_str() || self.is_inline_str() || self.is_atom_str() || self.is_heap_str()
    }

    #[inline]
    pub const fn is_object(self) -> bool {
        self.subtag() == TAG_OBJECT
    }

    #[inline]
    pub const fn is_array(self) -> bool {
        self.subtag() == TAG_ARRAY
    }

    #[inline]
    pub const fn is_function(self) -> bool {
        let st = self.subtag();
        st == TAG_FUNCTION || st == TAG_NATIVE_FN
    }

    #[inline]
    pub const fn is_js_function(self) -> bool {
        self.subtag() == TAG_FUNCTION
    }

    #[inline]
    pub const fn is_native_fn(self) -> bool {
        self.subtag() == TAG_NATIVE_FN
    }

    #[inline]
    pub const fn is_host_object(self) -> bool {
        self.subtag() == TAG_HOST_OBJ
    }

    #[inline]
    pub const fn is_symbol(self) -> bool {
        self.subtag() == TAG_SYMBOL
    }

    #[inline]
    pub const fn is_accessor(self) -> bool {
        self.subtag() == TAG_ACCESSOR
    }

    #[inline]
    pub const fn is_bigint(self) -> bool {
        self.subtag() == TAG_BIGINT
    }

    #[inline]
    pub const fn as_bool(self) -> Option<bool> {
        if self.is_bool() {
            Some(self.payload() != 0)
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_int32(self) -> Option<i32> {
        if self.is_int32() {
            Some(self.payload() as i32)
        } else {
            None
        }
    }

    #[inline]
    pub fn as_f64(self) -> Option<f64> {
        if self.is_double() {
            Some(f64::from_bits(self.0))
        } else {
            None
        }
    }

    #[inline]
    pub fn as_number(self) -> Option<f64> {
        if self.is_int32() {
            Some(self.payload() as i32 as f64)
        } else if self.is_double() {
            Some(f64::from_bits(self.0))
        } else {
            None
        }
    }

    #[inline]
    pub fn as_inline_ascii_bytes(self) -> Option<([u8; 6], usize)> {
        if self.is_empty_str() {
            return Some(([0u8; 6], 0));
        }
        let len = self.sso_len();
        if len == 0 {
            return None;
        }
        let mut buf = [0u8; 6];
        for (i, slot) in buf.iter_mut().take(len).enumerate() {
            *slot = ((self.0 >> (i * 8)) & 0xFF) as u8;
        }
        Some((buf, len))
    }

    #[inline]
    pub const fn as_atom_str(self) -> Option<AtomId> {
        if self.is_atom_str() {
            Some(AtomId(self.payload()))
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_heap_str(self) -> Option<StringId> {
        if self.is_heap_str() {
            Some(StringId(self.payload()))
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_object(self) -> Option<ObjectId> {
        if self.is_object() {
            Some(ObjectId(self.payload()))
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_array(self) -> Option<ArrayId> {
        if self.is_array() {
            Some(ArrayId(self.payload()))
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_function(self) -> Option<FunctionId> {
        if self.is_js_function() {
            Some(FunctionId(self.payload()))
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_native_fn(self) -> Option<NativeFnId> {
        if self.is_native_fn() {
            Some(NativeFnId(self.payload()))
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_host_object(self) -> Option<HostObjectId> {
        if self.is_host_object() {
            Some(HostObjectId(self.payload()))
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_symbol(self) -> Option<SymbolId> {
        if self.is_symbol() {
            Some(SymbolId(self.payload()))
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_accessor(self) -> Option<AccessorId> {
        if self.is_accessor() {
            Some(AccessorId(self.payload()))
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_bigint(self) -> Option<BigIntId> {
        if self.is_bigint() {
            Some(BigIntId(self.payload()))
        } else {
            None
        }
    }

    /// Zero-heap-access JS `typeof` tag resolution.
    #[inline]
    pub fn typeof_atom(self) -> AtomId {
        if self.is_undefined() || self.is_tdz() {
            AtomId::UNDEFINED
        } else if self.is_null() || self.is_object() || self.is_array() || self.is_host_object() {
            AtomId::OBJECT
        } else if self.is_bool() {
            AtomId::BOOLEAN
        } else if self.is_number() {
            AtomId::NUMBER
        } else if self.is_string() {
            AtomId::STRING
        } else if self.is_function() {
            AtomId::FUNCTION
        } else if self.is_bigint() {
            AtomId::BIGINT
        } else {
            AtomId::SYMBOL
        }
    }

    #[inline]
    pub fn to_number_lossy(self) -> f64 {
        if let Some(n) = self.as_number() {
            n
        } else if let Some(b) = self.as_bool() {
            if b {
                1.0
            } else {
                0.0
            }
        } else if self.is_null() {
            0.0
        } else {
            f64::NAN
        }
    }

    #[inline]
    pub fn is_truthy_non_string(self) -> Option<bool> {
        if self.is_undefined() || self.is_null() || self.is_tdz() {
            Some(false)
        } else if let Some(b) = self.as_bool() {
            Some(b)
        } else if let Some(i) = self.as_int32() {
            Some(i != 0)
        } else if let Some(f) = self.as_f64() {
            Some(f != 0.0 && !f.is_nan())
        } else if self.is_empty_str() {
            Some(false)
        } else if self.is_inline_str()
            || self.is_object()
            || self.is_array()
            || self.is_function()
            || self.is_host_object()
            || self.is_symbol()
        {
            Some(true)
        } else {
            None
        }
    }
}

impl std::fmt::Debug for JsValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_undefined() {
            write!(f, "Undefined")
        } else if self.is_null() {
            write!(f, "Null")
        } else if self.is_tdz() {
            write!(f, "UninitializedTDZ")
        } else if let Some(b) = self.as_bool() {
            write!(f, "Bool({b})")
        } else if let Some(i) = self.as_int32() {
            write!(f, "Int32({i})")
        } else if let Some(n) = self.as_f64() {
            write!(f, "Double({n})")
        } else if let Some((buf, len)) = self.as_inline_ascii_bytes() {
            let s = std::str::from_utf8(&buf[..len]).unwrap_or("<bad-sso>");
            write!(f, "InlineStr({s:?})")
        } else if let Some(a) = self.as_atom_str() {
            write!(f, "AtomStr({})", a.0)
        } else if let Some(s) = self.as_heap_str() {
            write!(f, "HeapStr({})", s.0)
        } else if let Some(o) = self.as_object() {
            write!(f, "Object({})", o.0)
        } else if let Some(a) = self.as_array() {
            write!(f, "Array({})", a.0)
        } else if let Some(fn_id) = self.as_function() {
            write!(f, "Function({})", fn_id.0)
        } else if let Some(nf) = self.as_native_fn() {
            write!(f, "NativeFn({})", nf.0)
        } else if let Some(h) = self.as_host_object() {
            write!(f, "HostObject({})", h.0)
        } else if let Some(bi) = self.as_bigint() {
            write!(f, "BigInt({})", bi.0)
        } else {
            write!(f, "Symbol({})", self.payload())
        }
    }
}
