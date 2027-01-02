use js_common::AtomId;

use crate::arena::{BigIntId, RealmId};
use crate::builtins::{define_method, define_method_atom};
use crate::embedder::VmError;
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let (obj_proto, num_proto, bool_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (r.object_proto, r.number_proto, r.boolean_proto)
    };

    // Number
    define_method(rt, num_proto, "toString", num_to_string);
    define_method(rt, num_proto, "valueOf", num_value_of);
    define_method(rt, num_proto, "toFixed", num_to_fixed);
    define_method(rt, num_proto, "toExponential", num_to_exponential);
    define_method(rt, num_proto, "toPrecision", num_to_precision);
    define_method(rt, num_proto, "toLocaleString", num_to_locale_string);
    rt.set_primitive_wrapper_value(num_proto, JsValue::from_int32(0));
    let number_name = rt.atoms.intern("Number");
    let num_ctor = rt.heap.register_native_ctor(number_name, ctor_number);
    rt.heap.set_native_fn_length(num_ctor, 1);
    let num_val = JsValue::from_native_fn(num_ctor);
    let num_backing = rt.heap.ensure_native_backing_object(num_ctor, obj_proto);
    rt.heap.set_own_property_with_flags(
        num_backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(num_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        num_proto,
        AtomId::CONSTRUCTOR.into(),
        num_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    define_method(rt, num_backing, "isNaN", num_is_nan);
    define_method(rt, num_backing, "isFinite", num_is_finite);
    define_method(rt, num_backing, "isInteger", num_is_integer);
    define_method(rt, num_backing, "isSafeInteger", num_is_safe_integer);
    define_method(rt, num_backing, "parseInt", global_parse_int);
    define_method(rt, num_backing, "parseFloat", global_parse_float);
    for (cname, cval) in [
        ("MAX_SAFE_INTEGER", 9_007_199_254_740_991.0),
        ("MIN_SAFE_INTEGER", -9_007_199_254_740_991.0),
        ("MAX_VALUE", f64::MAX),
        ("MIN_VALUE", 5e-324),
        ("POSITIVE_INFINITY", f64::INFINITY),
        ("NEGATIVE_INFINITY", f64::NEG_INFINITY),
        ("EPSILON", f64::EPSILON),
    ] {
        let atom = rt.atoms.intern(cname);
        rt.heap.set_own_property_with_flags(
            num_backing,
            atom.into(),
            JsValue::from_f64(cval),
            PropertyFlags::NON_ENUM_CONST,
        );
    }
    let nan_atom = rt.atoms.intern("NaN");
    rt.heap.set_own_property_with_flags(
        num_backing,
        nan_atom.into(),
        JsValue::NAN,
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.set_global(realm, number_name, num_val);

    // Boolean
    define_method(rt, bool_proto, "toString", bool_to_string);
    define_method(rt, bool_proto, "valueOf", bool_value_of);
    rt.set_primitive_wrapper_value(bool_proto, JsValue::FALSE);
    let boolean_name = rt.atoms.intern("Boolean");
    let bool_ctor = rt.heap.register_native_ctor(boolean_name, ctor_boolean);
    rt.heap.set_native_fn_length(bool_ctor, 1);
    let bool_val = JsValue::from_native_fn(bool_ctor);
    let bool_backing = rt.heap.ensure_native_backing_object(bool_ctor, obj_proto);
    rt.heap.set_own_property_with_flags(
        bool_backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(bool_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        bool_proto,
        AtomId::CONSTRUCTOR.into(),
        bool_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    rt.set_global(realm, boolean_name, bool_val);

    // Globals: parseInt, parseFloat, isNaN, isFinite
    let pi_atom = rt.atoms.intern("parseInt");
    let pf_atom = rt.atoms.intern("parseFloat");
    let isnan_atom = rt.atoms.intern("isNaN");
    let isfin_atom = rt.atoms.intern("isFinite");
    let pi_fn = rt.heap.register_native_fn(pi_atom, global_parse_int);
    let pf_fn = rt.heap.register_native_fn(pf_atom, global_parse_float);
    let isnan_fn = rt.heap.register_native_fn(isnan_atom, global_is_nan);
    let isfin_fn = rt.heap.register_native_fn(isfin_atom, global_is_finite);
    rt.set_global(realm, pi_atom, JsValue::from_native_fn(pi_fn));
    rt.set_global(realm, pf_atom, JsValue::from_native_fn(pf_fn));
    rt.set_global(realm, isnan_atom, JsValue::from_native_fn(isnan_fn));
    rt.set_global(realm, isfin_atom, JsValue::from_native_fn(isfin_fn));

    // Math
    let math_obj = rt.heap.alloc_object(Some(obj_proto));
    for (name, val) in [
        ("PI", std::f64::consts::PI),
        ("E", std::f64::consts::E),
        ("SQRT2", std::f64::consts::SQRT_2),
        ("LN2", std::f64::consts::LN_2),
        ("SQRT1_2", std::f64::consts::FRAC_1_SQRT_2),
        ("LN10", std::f64::consts::LN_10),
        ("LOG2E", std::f64::consts::LOG2_E),
        ("LOG10E", std::f64::consts::LOG10_E),
    ] {
        let a = rt.atoms.intern(name);
        rt.heap.set_own_property_with_flags(
            math_obj,
            a.into(),
            JsValue::from_f64(val),
            PropertyFlags::NON_ENUM_CONST,
        );
    }
    define_method_atom(rt, math_obj, AtomId::ABS, math_abs);
    define_method_atom(rt, math_obj, AtomId::FLOOR, math_floor);
    define_method_atom(rt, math_obj, AtomId::MAX, math_max);
    define_method_atom(rt, math_obj, AtomId::MIN, math_min);
    define_method(rt, math_obj, "ceil", math_ceil);
    define_method(rt, math_obj, "round", math_round);
    define_method(rt, math_obj, "trunc", math_trunc);
    define_method(rt, math_obj, "pow", math_pow);
    define_method(rt, math_obj, "sqrt", math_sqrt);
    define_method(rt, math_obj, "cbrt", math_cbrt);
    define_method(rt, math_obj, "hypot", math_hypot);
    define_method(rt, math_obj, "sin", math_sin);
    define_method(rt, math_obj, "cos", math_cos);
    define_method(rt, math_obj, "tan", math_tan);
    define_method(rt, math_obj, "asin", math_asin);
    define_method(rt, math_obj, "acos", math_acos);
    define_method(rt, math_obj, "atan", math_atan);
    define_method(rt, math_obj, "atan2", math_atan2);
    define_method(rt, math_obj, "sinh", math_sinh);
    define_method(rt, math_obj, "cosh", math_cosh);
    define_method(rt, math_obj, "tanh", math_tanh);
    define_method(rt, math_obj, "asinh", math_asinh);
    define_method(rt, math_obj, "acosh", math_acosh);
    define_method(rt, math_obj, "atanh", math_atanh);
    define_method(rt, math_obj, "expm1", math_expm1);
    define_method(rt, math_obj, "log1p", math_log1p);
    define_method(rt, math_obj, "fround", math_fround);
    define_method(rt, math_obj, "log", math_log);
    define_method(rt, math_obj, "log10", math_log10);
    define_method(rt, math_obj, "log2", math_log2);
    define_method(rt, math_obj, "exp", math_exp);
    define_method(rt, math_obj, "sign", math_sign);
    define_method(rt, math_obj, "clz32", math_clz32);
    define_method(rt, math_obj, "imul", math_imul);
    define_method(rt, math_obj, "random", math_random);
    rt.set_global(realm, AtomId::MATH, JsValue::from_object(math_obj));
}

fn parse_radix_uint(s: &str, radix: u32) -> f64 {
    if s.is_empty() {
        return f64::NAN;
    }
    let mut acc = 0.0f64;
    for ch in s.chars() {
        let Some(d) = ch.to_digit(radix) else {
            return f64::NAN;
        };
        acc = acc * f64::from(radix) + f64::from(d);
    }
    acc
}

pub(crate) fn parse_js_numeric_string(t: &str) -> f64 {
    if t.is_empty() {
        return 0.0;
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if let Some(rest) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return parse_radix_uint(rest, 16);
    }
    if let Some(rest) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        return parse_radix_uint(rest, 2);
    }
    if let Some(rest) = t.strip_prefix("0o").or_else(|| t.strip_prefix("0O")) {
        return parse_radix_uint(rest, 8);
    }
    let mut has_digit = false;
    for ch in t.chars() {
        match ch {
            '0'..='9' => has_digit = true,
            '+' | '-' | '.' | 'e' | 'E' => {}
            _ => return f64::NAN,
        }
    }
    if !has_digit {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

/// ECMAScript ToNumber (7.1.4), including user-defined `valueOf`/`toString`
/// conversion, string numeric parsing, and the BigInt/Symbol TypeErrors.
pub(crate) fn to_number_spec(rt: &mut Runtime, realm: RealmId, v: JsValue) -> Result<f64, VmError> {
    let prim = if Runtime::is_object_like(v) {
        rt.to_primitive(realm, v, "number")?
    } else {
        v
    };
    if prim.is_symbol() {
        return Err(VmError::TypeError(
            "Cannot convert a Symbol value to a number".into(),
        ));
    }
    if prim.is_bigint() {
        return Err(VmError::TypeError(
            "Cannot convert a BigInt value to a number".into(),
        ));
    }
    if let Some(n) = prim.as_number() {
        return Ok(n);
    }
    if prim.is_string() {
        let s = rt.format_value(prim);
        return Ok(parse_js_numeric_string(s.trim()));
    }
    if let Some(b) = prim.as_bool() {
        return Ok(if b { 1.0 } else { 0.0 });
    }
    if prim.is_null() {
        return Ok(0.0);
    }
    Ok(f64::NAN)
}

/// ECMAScript ToIntegerOrInfinity (7.1.5).
pub(crate) fn to_integer_or_infinity(
    rt: &mut Runtime,
    realm: RealmId,
    v: JsValue,
) -> Result<f64, VmError> {
    let n = to_number_spec(rt, realm, v)?;
    if n.is_nan() || n == 0.0 {
        return Ok(0.0);
    }
    if n.is_infinite() {
        return Ok(n);
    }
    Ok(n.trunc())
}

pub fn to_number_strict(rt: &Runtime, v: JsValue) -> f64 {
    if let Some(n) = v.as_number() {
        n
    } else if v.is_string() {
        let s = rt.format_value(v);
        let t = s.trim();
        parse_js_numeric_string(t)
    } else if let Some(obj_id) = v.as_object() {
        if let Some(prim) = rt.primitive_wrapper_value(obj_id) {
            if let Some(n) = prim.as_number() {
                return n;
            }
            if let Some(b) = prim.as_bool() {
                return if b { 1.0 } else { 0.0 };
            }
        }
        v.to_number_lossy()
    } else {
        v.to_number_lossy()
    }
}

fn bigint_value_to_f64(rt: &Runtime, id: BigIntId) -> f64 {
    let bi = rt.heap.bigints.get(id.0);
    let negative = bi.is_negative();
    match bi.to_string_radix(10) {
        Ok(text) => text.parse::<f64>().unwrap_or(if negative {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        }),
        Err(_) => {
            if negative {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            }
        }
    }
}

fn number_constructor_value(
    rt: &mut Runtime,
    realm: RealmId,
    first: Option<JsValue>,
) -> Result<f64, VmError> {
    let Some(first) = first else {
        return Ok(0.0);
    };
    let prim = if Runtime::is_object_like(first) {
        rt.to_primitive(realm, first, "number")?
    } else {
        first
    };
    if prim.is_symbol() {
        return Err(VmError::TypeError(
            "Cannot convert a Symbol value to a number".into(),
        ));
    }
    if let Some(id) = prim.as_bigint() {
        return Ok(bigint_value_to_f64(rt, id));
    }
    if let Some(n) = prim.as_number() {
        return Ok(n);
    }
    if prim.is_string() {
        let s = rt.format_value(prim);
        return Ok(parse_js_numeric_string(s.trim()));
    }
    if let Some(b) = prim.as_bool() {
        return Ok(if b { 1.0 } else { 0.0 });
    }
    if prim.is_null() {
        return Ok(0.0);
    }
    Ok(f64::NAN)
}

fn number_receiver(rt: &Runtime, this: JsValue, method: &str) -> Result<f64, VmError> {
    if let Some(n) = this.as_number() {
        return Ok(n);
    }
    if let Some(obj_id) = this.as_object() {
        if let Some(prim) = rt.primitive_wrapper_value(obj_id) {
            if let Some(n) = prim.as_number() {
                return Ok(n);
            }
        }
    }
    Err(VmError::TypeError(format!(
        "Number.prototype.{method} requires that 'this' be a Number"
    )))
}

fn boolean_receiver(rt: &Runtime, this: JsValue, method: &str) -> Result<bool, VmError> {
    if let Some(b) = this.as_bool() {
        return Ok(b);
    }
    if let Some(obj_id) = this.as_object() {
        if let Some(prim) = rt.primitive_wrapper_value(obj_id) {
            if let Some(b) = prim.as_bool() {
                return Ok(b);
            }
        }
    }
    Err(VmError::TypeError(format!(
        "Boolean.prototype.{method} requires that 'this' be a Boolean"
    )))
}

fn ctor_number(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let n = number_constructor_value(rt, realm, args.first().copied())?;
    let value = JsValue::from_number(n);
    if rt.is_native_construct_call() {
        let proto = rt.realms[realm.0 as usize].number_proto;
        Ok(rt.alloc_primitive_wrapper(realm, proto, value))
    } else {
        Ok(value)
    }
}

fn ctor_boolean(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let b = args.first().map(|&v| rt.is_truthy(v)).unwrap_or(false);
    let value = JsValue::from_bool(b);
    if rt.is_native_construct_call() {
        let proto = rt.realms[realm.0 as usize].boolean_proto;
        Ok(rt.alloc_primitive_wrapper(realm, proto, value))
    } else {
        Ok(value)
    }
}

fn bool_to_string(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let b = boolean_receiver(rt, this, "toString")?;
    let s = if b { "true" } else { "false" };
    Ok(JsValue::try_from_inline_ascii(s).unwrap())
}

fn bool_value_of(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let b = boolean_receiver(rt, this, "valueOf")?;
    Ok(JsValue::from_bool(b))
}

fn num_value_of(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let n = number_receiver(rt, this, "valueOf")?;
    Ok(JsValue::from_number(n))
}

fn num_to_string(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let n = number_receiver(rt, this, "toString")?;
    let radix = args
        .first()
        .filter(|v| !v.is_undefined())
        .map(|v| v.to_number_lossy() as i32)
        .unwrap_or(10);
    if !(2..=36).contains(&radix) {
        return Err(VmError::RangeError(
            "toString() radix must be between 2 and 36".into(),
        ));
    }
    if radix == 10 || !n.is_finite() {
        let s = rt.format_value(JsValue::from_number(n));
        return Ok(rt.alloc_string_value(&s));
    }
    let neg = n < 0.0;
    let mut val = n.abs().trunc() as u64;
    if val == 0 {
        return Ok(JsValue::try_from_inline_ascii("0").unwrap());
    }
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut buf = Vec::new();
    while val > 0 {
        buf.push(DIGITS[(val % radix as u64) as usize] as char);
        val /= radix as u64;
    }
    if neg {
        buf.push('-');
    }
    buf.reverse();
    let s: String = buf.into_iter().collect();
    Ok(rt.alloc_string_value(&s))
}

fn num_to_fixed(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let n = number_receiver(rt, this, "toFixed")?;
    let digits = args
        .first()
        .map(|v| v.to_number_lossy() as i32)
        .unwrap_or(0);
    if !(0..=100).contains(&digits) {
        return Err(VmError::RangeError(
            "toFixed() digits argument must be between 0 and 100".into(),
        ));
    }
    let s = format!("{:.*}", digits as usize, n);
    Ok(rt.alloc_string_value(&s))
}

fn format_exp(n: f64, digits: Option<usize>) -> String {
    if !n.is_finite() {
        return if n.is_nan() {
            "NaN".into()
        } else if n.is_sign_positive() {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    let raw = match digits {
        Some(d) => format!("{n:.d$e}"),
        None => format!("{n:e}"),
    };
    if let Some((mant, exp_str)) = raw.split_once('e') {
        let exp: i32 = exp_str.parse().unwrap_or(0);
        if exp >= 0 {
            format!("{mant}e+{exp}")
        } else {
            format!("{mant}e{exp}")
        }
    } else {
        raw
    }
}

fn num_to_exponential(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let n = number_receiver(rt, this, "toExponential")?;
    let digits = match args.first().copied() {
        None => None,
        Some(v) if v.is_undefined() => None,
        Some(v) => {
            let d = v.to_number_lossy() as i32;
            if !(0..=100).contains(&d) {
                return Err(VmError::RangeError(
                    "toExponential() argument must be between 0 and 100".into(),
                ));
            }
            Some(d as usize)
        }
    };
    let s = format_exp(n, digits);
    Ok(rt.alloc_string_value(&s))
}

fn num_to_precision(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let n = number_receiver(rt, this, "toPrecision")?;
    let Some(first) = args.first().copied().filter(|v| !v.is_undefined()) else {
        let s = rt.format_value(JsValue::from_number(n));
        return Ok(rt.alloc_string_value(&s));
    };
    if !n.is_finite() {
        return Ok(rt.alloc_string_value(&format_exp(n, None)));
    }
    let p = first.to_number_lossy() as i32;
    if !(1..=100).contains(&p) {
        return Err(VmError::RangeError(
            "toPrecision() argument must be between 1 and 100".into(),
        ));
    }
    let p_usize = p as usize;
    let abs = n.abs();
    let s = if abs == 0.0 {
        if p_usize == 1 {
            "0".into()
        } else {
            format!("0.{}", "0".repeat(p_usize - 1))
        }
    } else {
        let exp = abs.log10().floor() as i32;
        if exp < -6 || exp >= p {
            format_exp(n, Some(p_usize - 1))
        } else {
            let decimals = (p - 1 - exp).max(0) as usize;
            format!("{n:.decimals$}")
        }
    };
    Ok(rt.alloc_string_value(&s))
}

fn num_to_locale_string(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let n = number_receiver(rt, this, "toLocaleString")?;
    let s = format_locale_number(rt, n);
    Ok(rt.alloc_string_value(&s))
}

fn format_locale_number(rt: &Runtime, n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n.is_sign_positive() {
            "∞".into()
        } else {
            "-∞".into()
        };
    }
    if n == 0.0 {
        return if n.is_sign_negative() {
            "-0".into()
        } else {
            "0".into()
        };
    }
    let negative = n.is_sign_negative();
    let abs = n.abs();
    let text = if abs >= 1e21 {
        rt.format_value(JsValue::from_number(abs))
    } else {
        let rounded = format!("{abs:.3}");
        let trimmed = rounded.trim_end_matches('0').trim_end_matches('.');
        trimmed.to_string()
    };
    let (integer, fraction) = match text.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (text.as_str(), None),
    };
    let mut grouped = String::new();
    for (idx, ch) in integer.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.extend(grouped.chars().rev());
    if let Some(fraction) = fraction {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

fn num_is_safe_integer(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let v = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    Ok(JsValue::from_bool(
        v.as_number()
            .map(|n| n.is_finite() && n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0)
            .unwrap_or(false),
    ))
}

fn num_is_nan(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let v = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    Ok(JsValue::from_bool(
        v.as_number().map(|n| n.is_nan()).unwrap_or(false),
    ))
}

fn num_is_finite(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let v = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    Ok(JsValue::from_bool(
        v.as_number().map(|n| n.is_finite()).unwrap_or(false),
    ))
}

fn num_is_integer(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let v = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    Ok(JsValue::from_bool(
        v.as_number()
            .map(|n| n.is_finite() && n.fract() == 0.0)
            .unwrap_or(false),
    ))
}

fn global_is_nan(
    rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let v = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    Ok(JsValue::from_bool(to_number_strict(rt, v).is_nan()))
}

fn global_is_finite(
    rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let v = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    Ok(JsValue::from_bool(to_number_strict(rt, v).is_finite()))
}

fn global_parse_int(
    rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let raw = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_default();
    let s = raw.trim();
    let (neg, rest) = if let Some(r) = s.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = s.strip_prefix('+') {
        (false, r)
    } else {
        (false, s)
    };
    let mut radix = args
        .get(1)
        .filter(|v| !v.is_undefined())
        .map(|v| v.to_number_lossy() as i32)
        .unwrap_or(0);
    let rest = if radix == 0 || radix == 16 {
        if let Some(r) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
            radix = 16;
            r
        } else {
            if radix == 0 {
                radix = 10;
            }
            rest
        }
    } else {
        rest
    };
    if !(2..=36).contains(&radix) {
        return Ok(JsValue::NAN);
    }
    let mut acc = 0.0f64;
    let mut any = false;
    for ch in rest.chars() {
        let Some(d) = ch.to_digit(radix as u32) else {
            break;
        };
        any = true;
        acc = acc * (radix as f64) + (d as f64);
    }
    if !any {
        return Ok(JsValue::NAN);
    }
    Ok(JsValue::from_number(if neg { -acc } else { acc }))
}

fn global_parse_float(
    rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let raw = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_default();
    let s = raw.trim();
    // Accept leading valid prefix
    let mut end = 0usize;
    for (i, ch) in s.char_indices() {
        if ch.is_ascii_digit() || matches!(ch, '+' | '-' | '.' | 'e' | 'E') {
            end = i + ch.len_utf8();
        } else {
            break;
        }
    }
    while end > 0 {
        if let Ok(n) = s[..end].parse::<f64>() {
            return Ok(JsValue::from_number(n));
        }
        end -= 1;
    }
    Ok(JsValue::NAN)
}

fn math_abs(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .abs(),
    ))
}
fn math_floor(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .floor(),
    ))
}
fn math_ceil(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .ceil(),
    ))
}
fn math_round(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    let n = a
        .first()
        .copied()
        .unwrap_or(JsValue::UNDEFINED)
        .to_number_lossy();
    Ok(JsValue::from_number((n + 0.5).floor()))
}
fn math_trunc(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .trunc(),
    ))
}
fn math_pow(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    let x = a
        .first()
        .copied()
        .unwrap_or(JsValue::UNDEFINED)
        .to_number_lossy();
    let y = a
        .get(1)
        .copied()
        .unwrap_or(JsValue::UNDEFINED)
        .to_number_lossy();
    Ok(JsValue::from_number(x.powf(y)))
}
fn math_sqrt(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .sqrt(),
    ))
}
fn math_cbrt(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .cbrt(),
    ))
}
fn math_hypot(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let sum: f64 = args
        .iter()
        .map(|v| v.to_number_lossy())
        .map(|n| n * n)
        .sum();
    Ok(JsValue::from_number(sum.sqrt()))
}
fn math_sin(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .sin(),
    ))
}
fn math_cos(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .cos(),
    ))
}
fn math_tan(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .tan(),
    ))
}
fn math_log(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .ln(),
    ))
}
fn math_log10(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .log10(),
    ))
}
fn math_log2(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .log2(),
    ))
}
fn math_exp(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .exp(),
    ))
}
fn math_sign(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    let n = a
        .first()
        .copied()
        .unwrap_or(JsValue::UNDEFINED)
        .to_number_lossy();
    let s = if n.is_nan() {
        f64::NAN
    } else if n == 0.0 {
        n
    } else if n > 0.0 {
        1.0
    } else {
        -1.0
    };
    Ok(JsValue::from_number(s))
}
fn math_clz32(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    let x = a
        .first()
        .copied()
        .unwrap_or(JsValue::UNDEFINED)
        .to_number_lossy() as i64 as i32 as u32;
    Ok(JsValue::from_int32(x.leading_zeros() as i32))
}
fn math_imul(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    let x = a
        .first()
        .copied()
        .unwrap_or(JsValue::UNDEFINED)
        .to_number_lossy() as i64 as i32;
    let y = a
        .get(1)
        .copied()
        .unwrap_or(JsValue::UNDEFINED)
        .to_number_lossy() as i64 as i32;
    Ok(JsValue::from_int32(x.wrapping_mul(y)))
}
fn math_max(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if args.is_empty() {
        return Ok(JsValue::from_f64(f64::NEG_INFINITY));
    }
    let mut best = f64::NEG_INFINITY;
    for &a in args {
        let n = a.to_number_lossy();
        if n.is_nan() {
            return Ok(JsValue::NAN);
        }
        if n > best {
            best = n;
        }
    }
    Ok(JsValue::from_number(best))
}
fn math_min(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if args.is_empty() {
        return Ok(JsValue::from_f64(f64::INFINITY));
    }
    let mut best = f64::INFINITY;
    for &a in args {
        let n = a.to_number_lossy();
        if n.is_nan() {
            return Ok(JsValue::NAN);
        }
        if n < best {
            best = n;
        }
    }
    Ok(JsValue::from_number(best))
}
fn math_asin(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .asin(),
    ))
}
fn math_acos(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .acos(),
    ))
}
fn math_atan(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .atan(),
    ))
}
fn math_atan2(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    let y = a
        .first()
        .copied()
        .unwrap_or(JsValue::UNDEFINED)
        .to_number_lossy();
    let x = a
        .get(1)
        .copied()
        .unwrap_or(JsValue::UNDEFINED)
        .to_number_lossy();
    Ok(JsValue::from_number(y.atan2(x)))
}
fn math_sinh(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .sinh(),
    ))
}
fn math_cosh(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .cosh(),
    ))
}
fn math_tanh(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .tanh(),
    ))
}
fn math_asinh(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .asinh(),
    ))
}
fn math_acosh(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .acosh(),
    ))
}
fn math_atanh(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .atanh(),
    ))
}
fn math_expm1(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .exp_m1(),
    ))
}
fn math_log1p(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(
        a.first()
            .copied()
            .unwrap_or(JsValue::UNDEFINED)
            .to_number_lossy()
            .ln_1p(),
    ))
}
fn math_fround(
    _rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    let n = a
        .first()
        .copied()
        .unwrap_or(JsValue::UNDEFINED)
        .to_number_lossy();
    Ok(JsValue::from_number((n as f32) as f64))
}
fn math_random(
    rt: &mut Runtime,
    _r: RealmId,
    _t: JsValue,
    _a: &[JsValue],
) -> Result<JsValue, VmError> {
    // Simple deterministic LCG seeded from host time/state for zero dependencies.
    let seed = rt.next_random_u64();
    let f = ((seed >> 11) as f64) / ((1u64 << 53) as f64);
    Ok(JsValue::from_f64(f))
}
