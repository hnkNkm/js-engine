use js_common::AtomId;

use crate::arena::RealmId;
use crate::bigint::JsBigInt;
use crate::builtins::define_method;
use crate::embedder::VmError;
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let (obj_proto, bi_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (r.object_proto, r.bigint_proto)
    };

    define_method(rt, bi_proto, "toString", proto_to_string);
    define_method(rt, bi_proto, "valueOf", proto_value_of);

    // BigInt is NOT a constructor (`new BigInt(1)` throws TypeError per ES spec).
    let name_atom = rt.intern("BigInt");
    let ctor_id = rt.heap.register_native_fn(name_atom, fn_bigint);
    let ctor_val = JsValue::from_native_fn(ctor_id);
    let backing = rt.heap.ensure_native_backing_object(ctor_id, obj_proto);
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(bi_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        bi_proto,
        AtomId::CONSTRUCTOR.into(),
        ctor_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    define_method(rt, backing, "asIntN", static_as_int_n);
    define_method(rt, backing, "asUintN", static_as_uint_n);
    rt.set_global(realm, name_atom, ctor_val);
}

fn fn_bigint(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let raw = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let prim = if raw.is_object() {
        rt.to_primitive(realm, raw, "number")?
    } else {
        raw
    };
    let bi = if let Some(id) = prim.as_bigint() {
        rt.heap.bigints.get(id.0).clone()
    } else if let Some(i) = prim.as_int32() {
        JsBigInt::from_i64(i as i64)
    } else if let Some(f) = prim.as_f64() {
        JsBigInt::from_f64_exact(f).map_err(VmError::RangeError)?
    } else if let Some(b) = prim.as_bool() {
        JsBigInt::from_i64(i64::from(b))
    } else if prim.is_string() {
        let s = rt.format_value(prim);
        JsBigInt::parse_str(&s).map_err(|msg| {
            if msg.contains("Maximum BigInt size") {
                VmError::RangeError(msg)
            } else {
                VmError::SyntaxError(msg)
            }
        })?
    } else {
        return Err(VmError::TypeError(
            "Cannot convert value to a BigInt".into(),
        ));
    };
    Ok(rt.alloc_bigint_value(bi))
}

fn static_as_int_n(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let bits_f = args.first().map(|v| v.to_number_lossy()).unwrap_or(0.0);
    if !bits_f.is_finite() || bits_f < 0.0 {
        return Err(VmError::RangeError(
            "Invalid bit width for BigInt.asIntN".into(),
        ));
    }
    let Some(bi_id) = args.get(1).copied().and_then(|v| v.as_bigint()) else {
        return Err(VmError::TypeError("BigInt.asIntN requires a BigInt".into()));
    };
    if bits_f.trunc() > crate::bigint::MAX_BIGINT_BITS as f64 {
        return Err(VmError::RangeError("Maximum BigInt size exceeded".into()));
    }
    let bits = bits_f.trunc() as usize;
    let out = rt
        .heap
        .bigints
        .get(bi_id.0)
        .try_as_int_n(bits)
        .map_err(VmError::RangeError)?;
    Ok(rt.alloc_bigint_value(out))
}

fn static_as_uint_n(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let bits_f = args.first().map(|v| v.to_number_lossy()).unwrap_or(0.0);
    if !bits_f.is_finite() || bits_f < 0.0 {
        return Err(VmError::RangeError(
            "Invalid bit width for BigInt.asUintN".into(),
        ));
    }
    let Some(bi_id) = args.get(1).copied().and_then(|v| v.as_bigint()) else {
        return Err(VmError::TypeError(
            "BigInt.asUintN requires a BigInt".into(),
        ));
    };
    if bits_f.trunc() > crate::bigint::MAX_BIGINT_BITS as f64 {
        return Err(VmError::RangeError("Maximum BigInt size exceeded".into()));
    }
    let bits = bits_f.trunc() as usize;
    let out = rt
        .heap
        .bigints
        .get(bi_id.0)
        .try_as_uint_n(bits)
        .map_err(VmError::RangeError)?;
    Ok(rt.alloc_bigint_value(out))
}

fn proto_to_string(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(bi_id) = this.as_bigint() else {
        return Err(VmError::TypeError(
            "BigInt.prototype.toString requires a BigInt".into(),
        ));
    };
    let radix = args
        .first()
        .filter(|v| !v.is_undefined())
        .map(|v| v.to_number_lossy() as i32)
        .unwrap_or(10);
    if !(2..=36).contains(&radix) {
        return Err(VmError::RangeError(
            "toString() radix argument must be between 2 and 36".into(),
        ));
    }
    let s = rt
        .heap
        .bigints
        .get(bi_id.0)
        .to_string_radix(radix as u32)
        .map_err(VmError::RangeError)?;
    Ok(rt.alloc_string_value(&s))
}

fn proto_value_of(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    if this.is_bigint() {
        Ok(this)
    } else if let Some(obj_id) = this.as_object() {
        if let Some(v) = rt.primitive_wrapper_value(obj_id) {
            if v.is_bigint() {
                return Ok(v);
            }
        }
        Err(VmError::TypeError(
            "BigInt.prototype.valueOf requires a BigInt".into(),
        ))
    } else {
        Err(VmError::TypeError(
            "BigInt.prototype.valueOf requires a BigInt".into(),
        ))
    }
}
