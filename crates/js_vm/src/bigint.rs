use std::cmp::Ordering;

/// Maximum number of bits accepted by BigInt shift/bit-width operations.
pub const MAX_BIGINT_BITS: usize = 1_000_000;
const MAX_BIGINT_PARSE_DIGITS: usize = 10_000;
const MAX_BIGINT_POW_BITS: usize = 100_000;
const MAX_BIGINT_STRING_BITS: usize = 65_536;

/// Zero-dependency arbitrary-precision signed integer (`BigInt`).
///
/// Representation:
/// - `sign`: `0` for zero (with empty `limbs`), `1` for positive, `-1` for negative.
/// - `limbs`: little-endian base-`2^32` magnitude digits with no trailing zero limbs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JsBigInt {
    sign: i8,
    limbs: Vec<u32>,
}

impl Default for JsBigInt {
    fn default() -> Self {
        Self::zero()
    }
}

impl JsBigInt {
    #[inline]
    pub const fn zero() -> Self {
        Self {
            sign: 0,
            limbs: Vec::new(),
        }
    }

    #[inline]
    pub const fn is_zero(&self) -> bool {
        self.sign == 0
    }

    #[inline]
    pub const fn is_negative(&self) -> bool {
        self.sign < 0
    }

    /// Heap bytes used by this value's limb vector (excluding the fixed
    /// arena-slot overhead counted separately).
    #[inline]
    pub fn heap_bytes(&self) -> usize {
        self.limbs.len().saturating_mul(std::mem::size_of::<u32>())
    }

    fn bit_len(&self) -> usize {
        match self.limbs.last() {
            Some(&top) if top != 0 => {
                (self.limbs.len() - 1) * 32 + (32 - top.leading_zeros() as usize)
            }
            _ => 0,
        }
    }

    fn normalize(mut sign: i8, mut limbs: Vec<u32>) -> Self {
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
        if limbs.is_empty() {
            sign = 0;
        }
        Self { sign, limbs }
    }

    pub fn from_u64(v: u64) -> Self {
        if v == 0 {
            return Self::zero();
        }
        let lo = v as u32;
        let hi = (v >> 32) as u32;
        if hi == 0 {
            Self {
                sign: 1,
                limbs: vec![lo],
            }
        } else {
            Self {
                sign: 1,
                limbs: vec![lo, hi],
            }
        }
    }

    pub fn from_i64(v: i64) -> Self {
        if v == 0 {
            return Self::zero();
        }
        if v > 0 {
            Self::from_u64(v as u64)
        } else {
            let mag = v.unsigned_abs();
            let mut b = Self::from_u64(mag);
            b.sign = -1;
            b
        }
    }

    pub fn from_f64_exact(f: f64) -> Result<Self, String> {
        if !f.is_finite() || f.fract() != 0.0 {
            return Err(format!(
                "The number {f} cannot be converted to a BigInt because it is not an integer"
            ));
        }
        if f == 0.0 {
            return Ok(Self::zero());
        }
        let bits = f.to_bits();
        let neg = (bits >> 63) != 0;
        let exp_raw = ((bits >> 52) & 0x7FF) as i32;
        let frac = bits & ((1u64 << 52) - 1);
        let mantissa = frac | (1u64 << 52);
        let exp = exp_raw - 1023 - 52;
        let mag = if exp >= 0 {
            Self::from_u64(mantissa).shl_u32(exp as usize)
        } else {
            Self::from_u64(mantissa >> ((-exp) as u32))
        };
        Ok(if neg { mag.neg() } else { mag })
    }

    pub fn parse_str(input: &str) -> Result<Self, String> {
        let s = input.trim().replace('_', "");
        if s.is_empty() {
            return Ok(Self::zero());
        }
        let (neg, rest) = if let Some(r) = s.strip_prefix('-') {
            (true, r)
        } else if let Some(r) = s.strip_prefix('+') {
            (false, r)
        } else {
            (false, s.as_str())
        };
        let (radix, digits) =
            if let Some(r) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
                (16u32, r)
            } else if let Some(r) = rest.strip_prefix("0o").or_else(|| rest.strip_prefix("0O")) {
                (8u32, r)
            } else if let Some(r) = rest.strip_prefix("0b").or_else(|| rest.strip_prefix("0B")) {
                (2u32, r)
            } else {
                (10u32, rest)
            };
        if digits.is_empty() {
            return Err(format!("Cannot convert {input} to a BigInt"));
        }
        if digits.len() > MAX_BIGINT_PARSE_DIGITS {
            return Err("Maximum BigInt size exceeded".into());
        }
        let mut acc = Self::zero();
        for ch in digits.chars() {
            let Some(d) = ch.to_digit(radix) else {
                return Err(format!("Cannot convert {input} to a BigInt"));
            };
            acc = mul_small(&acc.limbs, radix);
            if d > 0 {
                acc = add_small(&acc.limbs, d);
            }
        }
        if neg && !acc.is_zero() {
            acc.sign = -1;
        }
        Ok(acc)
    }

    pub fn to_string_radix(&self, radix: u32) -> Result<String, String> {
        if !(2..=36).contains(&radix) {
            return Err("toString() radix argument must be between 2 and 36".into());
        }
        if self.is_zero() {
            return Ok("0".into());
        }
        if self.bit_len() > MAX_BIGINT_STRING_BITS {
            return Err("Maximum BigInt size exceeded".into());
        }
        const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
        let mut rem_limbs = self.limbs.clone();
        let mut chars = Vec::new();
        while !rem_limbs.is_empty() {
            let (q, r) = div_mod_small(&rem_limbs, radix);
            chars.push(DIGITS[r as usize] as char);
            rem_limbs = q;
        }
        if self.sign < 0 {
            chars.push('-');
        }
        chars.reverse();
        Ok(chars.into_iter().collect())
    }

    pub fn to_u64_wrapping(&self) -> u64 {
        let lo = self.limbs.first().copied().unwrap_or(0) as u64;
        let hi = self.limbs.get(1).copied().unwrap_or(0) as u64;
        let mag = lo | (hi << 32);
        if self.sign < 0 {
            mag.wrapping_neg()
        } else {
            mag
        }
    }

    pub fn to_i64_wrapping(&self) -> i64 {
        self.to_u64_wrapping() as i64
    }

    pub fn to_usize_checked(&self) -> Option<usize> {
        if self.sign < 0 {
            return None;
        }
        if self.limbs.len() > 2 {
            return None;
        }
        usize::try_from(self.to_u64_wrapping()).ok()
    }

    pub fn neg(&self) -> Self {
        Self {
            sign: -self.sign,
            limbs: self.limbs.clone(),
        }
    }

    pub fn cmp_bigint(&self, other: &Self) -> Ordering {
        match self.sign.cmp(&other.sign) {
            Ordering::Equal => {
                if self.sign == 0 {
                    Ordering::Equal
                } else {
                    let mag = cmp_mag(&self.limbs, &other.limbs);
                    if self.sign > 0 {
                        mag
                    } else {
                        mag.reverse()
                    }
                }
            }
            ord => ord,
        }
    }

    pub fn cmp_f64(&self, f: f64) -> Option<Ordering> {
        if f.is_nan() {
            return None;
        }
        if f.is_infinite() {
            return Some(if f.is_sign_positive() {
                Ordering::Less
            } else {
                Ordering::Greater
            });
        }
        if f == 0.0 {
            return Some(self.sign.cmp(&0));
        }
        if self.sign == 0 {
            return Some(if f > 0.0 {
                Ordering::Less
            } else {
                Ordering::Greater
            });
        }
        if self.sign < 0 && f > 0.0 {
            return Some(Ordering::Less);
        }
        if self.sign > 0 && f < 0.0 {
            return Some(Ordering::Greater);
        }
        let trunc = f.trunc();
        let trunc_bi = Self::from_f64_exact(trunc).unwrap();
        let ord = self.cmp_bigint(&trunc_bi);
        if ord != Ordering::Equal {
            return Some(ord);
        }
        let frac = f - trunc;
        if frac == 0.0 {
            Some(Ordering::Equal)
        } else if frac > 0.0 {
            Some(Ordering::Less)
        } else {
            Some(Ordering::Greater)
        }
    }

    pub fn add(&self, other: &Self) -> Self {
        match (self.sign, other.sign) {
            (0, _) => other.clone(),
            (_, 0) => self.clone(),
            (sa, sb) if sa == sb => Self::normalize(sa, add_mag(&self.limbs, &other.limbs)),
            (sa, _) => match cmp_mag(&self.limbs, &other.limbs) {
                Ordering::Equal => Self::zero(),
                Ordering::Greater => Self::normalize(sa, sub_mag(&self.limbs, &other.limbs)),
                Ordering::Less => Self::normalize(-sa, sub_mag(&other.limbs, &self.limbs)),
            },
        }
    }

    pub fn sub(&self, other: &Self) -> Self {
        self.add(&other.neg())
    }

    pub fn mul(&self, other: &Self) -> Self {
        if self.sign == 0 || other.sign == 0 {
            return Self::zero();
        }
        Self::normalize(self.sign * other.sign, mul_mag(&self.limbs, &other.limbs))
    }

    pub fn div_rem(&self, other: &Self) -> Result<(Self, Self), String> {
        if other.is_zero() {
            return Err("Division by zero".into());
        }
        if self.is_zero() {
            return Ok((Self::zero(), Self::zero()));
        }
        let (q_mag, r_mag) = div_mod_mag(&self.limbs, &other.limbs);
        let q = Self::normalize(self.sign * other.sign, q_mag);
        let r = Self::normalize(self.sign, r_mag);
        Ok((q, r))
    }

    pub fn pow(&self, exp: &Self) -> Result<Self, String> {
        if exp.is_negative() {
            return Err("Exponent must be positive".into());
        }
        if exp.is_zero() {
            return Ok(Self::from_u64(1));
        }
        if self.is_zero() {
            return Ok(Self::zero());
        }
        let Some(mut e) = exp.to_usize_checked() else {
            return Err("BigInt exponent too large".into());
        };
        if self.bit_len().saturating_mul(e) > MAX_BIGINT_POW_BITS {
            return Err("Maximum BigInt size exceeded".into());
        }
        let mut base = self.clone();
        let mut result = Self::from_u64(1);
        while e > 0 {
            if (e & 1) == 1 {
                result = result.mul(&base);
            }
            e >>= 1;
            if e > 0 {
                base = base.mul(&base);
            }
        }
        Ok(result)
    }

    /// Infinite two's-complement bitwise NOT: `~x = -(x + 1)`.
    pub fn bit_not(&self) -> Self {
        self.add(&Self::from_i64(1)).neg()
    }

    fn to_twos_complement(&self, len: usize) -> Vec<u32> {
        if self.sign >= 0 {
            let mut v = self.limbs.clone();
            v.resize(len, 0);
            v
        } else {
            // Two's complement of -m is (~m) + 1.
            let mut v = vec![0u32; len];
            let mut carry = 1u64;
            for (i, slot) in v.iter_mut().enumerate() {
                let d = self.limbs.get(i).copied().unwrap_or(0);
                let inv = (!d) as u64 + carry;
                *slot = inv as u32;
                carry = inv >> 32;
            }
            v
        }
    }

    fn from_twos_complement(neg: bool, mut limbs: Vec<u32>) -> Self {
        if !neg {
            Self::normalize(1, limbs)
        } else {
            // Negate back: (~limbs) + 1
            let mut carry = 1u64;
            for slot in &mut limbs {
                let inv = (!*slot) as u64 + carry;
                *slot = inv as u32;
                carry = inv >> 32;
            }
            if carry > 0 {
                limbs.push(carry as u32);
            }
            Self::normalize(-1, limbs)
        }
    }

    pub fn bit_and(&self, other: &Self) -> Self {
        let len = self.limbs.len().max(other.limbs.len());
        let a = self.to_twos_complement(len);
        let b = other.to_twos_complement(len);
        let neg = self.is_negative() && other.is_negative();
        let out: Vec<u32> = a.iter().zip(b.iter()).map(|(x, y)| x & y).collect();
        Self::from_twos_complement(neg, out)
    }

    pub fn bit_or(&self, other: &Self) -> Self {
        let len = self.limbs.len().max(other.limbs.len());
        let a = self.to_twos_complement(len);
        let b = other.to_twos_complement(len);
        let neg = self.is_negative() || other.is_negative();
        let out: Vec<u32> = a.iter().zip(b.iter()).map(|(x, y)| x | y).collect();
        Self::from_twos_complement(neg, out)
    }

    pub fn bit_xor(&self, other: &Self) -> Self {
        let len = self.limbs.len().max(other.limbs.len());
        let a = self.to_twos_complement(len);
        let b = other.to_twos_complement(len);
        let neg = self.is_negative() ^ other.is_negative();
        let out: Vec<u32> = a.iter().zip(b.iter()).map(|(x, y)| x ^ y).collect();
        Self::from_twos_complement(neg, out)
    }

    fn shl_u32(&self, bits: usize) -> Self {
        if self.is_zero() || bits == 0 {
            return self.clone();
        }
        let word_shift = bits / 32;
        let bit_shift = (bits % 32) as u32;
        let mut out = vec![0u32; word_shift];
        let mut carry = 0u32;
        for &d in &self.limbs {
            if bit_shift == 0 {
                out.push(d);
            } else {
                out.push((d << bit_shift) | carry);
                carry = d >> (32 - bit_shift);
            }
        }
        if carry != 0 {
            out.push(carry);
        }
        Self::normalize(self.sign, out)
    }

    fn shr_u32(&self, bits: usize) -> Self {
        if self.is_zero() || bits == 0 {
            return self.clone();
        }
        let word_shift = bits / 32;
        let bit_shift = (bits % 32) as u32;
        if self.sign > 0 {
            if word_shift >= self.limbs.len() {
                return Self::zero();
            }
            let mut out = Vec::with_capacity(self.limbs.len() - word_shift);
            for i in word_shift..self.limbs.len() {
                let lo = self.limbs[i];
                let hi = self.limbs.get(i + 1).copied().unwrap_or(0);
                let v = if bit_shift == 0 {
                    lo
                } else {
                    (lo >> bit_shift) | (hi << (32 - bit_shift))
                };
                out.push(v);
            }
            Self::normalize(1, out)
        } else {
            // Arithmetic right shift for negative: floor(x / 2^bits) = ~((~x) >> bits)
            let inv = self.bit_not();
            inv.shr_u32(bits).bit_not()
        }
    }

    pub fn shl(&self, shift: &Self) -> Result<Self, String> {
        if shift.is_zero() {
            return Ok(self.clone());
        }
        if shift.is_negative() {
            let mag = shift.neg();
            let Some(n) = mag.to_usize_checked() else {
                return Ok(if self.is_negative() {
                    Self::from_i64(-1)
                } else {
                    Self::zero()
                });
            };
            Ok(self.shr_u32(n))
        } else {
            let Some(n) = shift.to_usize_checked() else {
                return Err("Maximum BigInt size exceeded".into());
            };
            if n > MAX_BIGINT_BITS {
                return Err("Maximum BigInt size exceeded".into());
            }
            Ok(self.shl_u32(n))
        }
    }

    pub fn shr(&self, shift: &Self) -> Result<Self, String> {
        self.shl(&shift.neg())
    }

    pub fn try_as_uint_n(&self, bits: usize) -> Result<Self, String> {
        if bits > MAX_BIGINT_BITS {
            return Err("Maximum BigInt size exceeded".into());
        }
        if bits == 0 {
            return Ok(Self::zero());
        }
        let words = bits.div_ceil(32);
        let mut v = self.to_twos_complement(words);
        let rem_bits = bits % 32;
        if rem_bits != 0 {
            let mask = (1u32 << rem_bits) - 1;
            v[words - 1] &= mask;
        }
        Ok(Self::normalize(1, v))
    }

    pub fn as_uint_n(&self, bits: usize) -> Self {
        self.try_as_uint_n(bits).unwrap_or_else(|_| Self::zero())
    }

    pub fn try_as_int_n(&self, bits: usize) -> Result<Self, String> {
        if bits > MAX_BIGINT_BITS {
            return Err("Maximum BigInt size exceeded".into());
        }
        if bits == 0 {
            return Ok(Self::zero());
        }
        let u = self.try_as_uint_n(bits)?;
        let high_word = (bits - 1) / 32;
        let high_bit = (bits - 1) % 32;
        let is_neg = (u.limbs.get(high_word).copied().unwrap_or(0) & (1u32 << high_bit)) != 0;
        if is_neg {
            let modulus = Self::from_u64(1).shl_u32(bits);
            Ok(u.sub(&modulus))
        } else {
            Ok(u)
        }
    }

    pub fn as_int_n(&self, bits: usize) -> Self {
        self.try_as_int_n(bits).unwrap_or_else(|_| Self::zero())
    }
}

fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
    match a.len().cmp(&b.len()) {
        Ordering::Equal => {
            for i in (0..a.len()).rev() {
                match a[i].cmp(&b[i]) {
                    Ordering::Equal => {}
                    ord => return ord,
                }
            }
            Ordering::Equal
        }
        ord => ord,
    }
}

fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let len = a.len().max(b.len());
    let mut out = Vec::with_capacity(len + 1);
    let mut carry = 0u64;
    for i in 0..len {
        let sum =
            a.get(i).copied().unwrap_or(0) as u64 + b.get(i).copied().unwrap_or(0) as u64 + carry;
        out.push(sum as u32);
        carry = sum >> 32;
    }
    if carry > 0 {
        out.push(carry as u32);
    }
    out
}

fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0i64;
    for (i, &da) in a.iter().enumerate() {
        let db = b.get(i).copied().unwrap_or(0) as i64;
        let diff = (da as i64) - db - borrow;
        if diff < 0 {
            out.push((diff + (1i64 << 32)) as u32);
            borrow = 1;
        } else {
            out.push(diff as u32);
            borrow = 0;
        }
    }
    out
}

fn mul_small(a: &[u32], m: u32) -> JsBigInt {
    if a.is_empty() || m == 0 {
        return JsBigInt::zero();
    }
    let mut out = Vec::with_capacity(a.len() + 1);
    let mut carry = 0u64;
    for &d in a {
        let p = (d as u64) * (m as u64) + carry;
        out.push(p as u32);
        carry = p >> 32;
    }
    if carry > 0 {
        out.push(carry as u32);
    }
    JsBigInt::normalize(1, out)
}

fn add_small(a: &[u32], add: u32) -> JsBigInt {
    let mut out = a.to_vec();
    let mut carry = add as u64;
    for slot in &mut out {
        let s = (*slot as u64) + carry;
        *slot = s as u32;
        carry = s >> 32;
        if carry == 0 {
            break;
        }
    }
    if carry > 0 {
        out.push(carry as u32);
    }
    JsBigInt::normalize(1, out)
}

fn div_mod_small(a: &[u32], d: u32) -> (Vec<u32>, u32) {
    let mut q = vec![0u32; a.len()];
    let mut rem = 0u64;
    let d64 = d as u64;
    for i in (0..a.len()).rev() {
        let cur = (rem << 32) | (a[i] as u64);
        q[i] = (cur / d64) as u32;
        rem = cur % d64;
    }
    while q.last() == Some(&0) {
        q.pop();
    }
    (q, rem as u32)
}

fn mul_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = vec![0u32; a.len() + b.len()];
    for (i, &da) in a.iter().enumerate() {
        let mut carry = 0u64;
        for (j, &db) in b.iter().enumerate() {
            let cur = out[i + j] as u64 + (da as u64) * (db as u64) + carry;
            out[i + j] = cur as u32;
            carry = cur >> 32;
        }
        out[i + b.len()] = (out[i + b.len()] as u64 + carry) as u32;
    }
    out
}

fn div_mod_mag(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
    match cmp_mag(a, b) {
        Ordering::Less => return (Vec::new(), a.to_vec()),
        Ordering::Equal => return (vec![1], Vec::new()),
        Ordering::Greater => {}
    }
    if b.len() == 1 {
        let (q, r) = div_mod_small(a, b[0]);
        return (q, if r == 0 { Vec::new() } else { vec![r] });
    }
    // Simple binary long division (zero-dep, exact for any arbitrary size).
    let mut q = vec![0u32; a.len()];
    let mut rem = JsBigInt::zero();
    let div_bi = JsBigInt::normalize(1, b.to_vec());
    let total_bits = a.len() * 32;
    for bit_idx in (0..total_bits).rev() {
        rem = rem.shl_u32(1);
        let word = (a[bit_idx / 32] >> (bit_idx % 32)) & 1;
        if word != 0 {
            rem = add_small(&rem.limbs, 1);
        }
        if cmp_mag(&rem.limbs, &div_bi.limbs) != Ordering::Less {
            rem = JsBigInt::normalize(1, sub_mag(&rem.limbs, &div_bi.limbs));
            q[bit_idx / 32] |= 1u32 << (bit_idx % 32);
        }
    }
    while q.last() == Some(&0) {
        q.pop();
    }
    (q, rem.limbs)
}
