use js_common::AtomId;

use crate::arena::{BufferId, ObjectId, RealmId, SymbolId};
use crate::bigint::JsBigInt;
use crate::builtins::number_math::{to_integer_or_infinity, to_number_spec};
use crate::builtins::{define_method, define_method_with_length};
use crate::embedder::VmError;
use crate::heap::{BufferData, ExoticData, NativeFn, ObjectRecord};
use crate::shape::{PropKey, PropertyFlags};
use crate::value::JsValue;
use crate::vm::Runtime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypedArrayKind {
    Int8,
    Uint8,
    Uint8Clamped,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Float32,
    Float64,
    BigInt64,
    BigUint64,
}

impl TypedArrayKind {
    #[inline]
    pub fn elem_size(self) -> usize {
        match self {
            Self::Int8 | Self::Uint8 | Self::Uint8Clamped => 1,
            Self::Int16 | Self::Uint16 => 2,
            Self::Int32 | Self::Uint32 | Self::Float32 => 4,
            Self::Float64 | Self::BigInt64 | Self::BigUint64 => 8,
        }
    }

    #[inline]
    pub fn name(self) -> &'static str {
        match self {
            Self::Int8 => "Int8Array",
            Self::Uint8 => "Uint8Array",
            Self::Uint8Clamped => "Uint8ClampedArray",
            Self::Int16 => "Int16Array",
            Self::Uint16 => "Uint16Array",
            Self::Int32 => "Int32Array",
            Self::Uint32 => "Uint32Array",
            Self::Float32 => "Float32Array",
            Self::Float64 => "Float64Array",
            Self::BigInt64 => "BigInt64Array",
            Self::BigUint64 => "BigUint64Array",
        }
    }

    #[inline]
    pub fn index(self) -> usize {
        match self {
            Self::Int8 => 0,
            Self::Uint8 => 1,
            Self::Uint8Clamped => 2,
            Self::Int16 => 3,
            Self::Uint16 => 4,
            Self::Int32 => 5,
            Self::Uint32 => 6,
            Self::Float32 => 7,
            Self::Float64 => 8,
            Self::BigInt64 => 9,
            Self::BigUint64 => 10,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TypedArrayRecord {
    pub kind: TypedArrayKind,
    pub buffer_obj: ObjectId,
    pub buffer_id: BufferId,
    pub byte_offset: usize,
    pub length: usize,
    /// True for a length-tracking view over a resizable/growable buffer.
    pub length_tracking: bool,
}

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let (obj_proto, buf_proto, ta_proto, ta_protos, dv_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (
            r.object_proto,
            r.array_buffer_proto,
            r.typed_array_proto,
            r.typed_array_protos,
            r.data_view_proto,
        )
    };

    // ArrayBuffer
    define_method_with_length(rt, buf_proto, "slice", buf_slice, 2);
    define_method_with_length(rt, buf_proto, "resize", buf_resize, 1);
    define_method_with_length(rt, buf_proto, "transfer", buf_transfer, 0);
    define_method_with_length(
        rt,
        buf_proto,
        "transferToFixedLength",
        buf_transfer_fixed,
        0,
    );
    define_accessor_getter(
        rt,
        buf_proto,
        AtomId::BYTE_LENGTH.into(),
        "get byteLength",
        buf_byte_length_getter,
    );
    let max_atom = rt.intern("maxByteLength");
    define_accessor_getter(
        rt,
        buf_proto,
        max_atom.into(),
        "get maxByteLength",
        buf_max_byte_length_getter,
    );
    let resizable_atom = rt.intern("resizable");
    define_accessor_getter(
        rt,
        buf_proto,
        resizable_atom.into(),
        "get resizable",
        buf_resizable_getter,
    );
    let detached_atom = rt.intern("detached");
    define_accessor_getter(
        rt,
        buf_proto,
        detached_atom.into(),
        "get detached",
        buf_detached_getter,
    );
    let ab_tag = rt.alloc_string_value("ArrayBuffer");
    rt.heap.set_own_property_with_flags(
        buf_proto,
        SymbolId::TO_STRING_TAG.into(),
        ab_tag,
        PropertyFlags(PropertyFlags::CONFIGURABLE),
    );
    let buf_ctor = rt
        .heap
        .register_native_ctor(AtomId::ARRAY_BUFFER, ctor_array_buffer);
    let buf_ctor_val = JsValue::from_native_fn(buf_ctor);
    let buf_backing = rt.heap.ensure_native_backing_object(buf_ctor, obj_proto);
    rt.heap.set_own_property_with_flags(
        buf_backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(buf_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    define_method(rt, buf_backing, "isView", buf_is_view);
    rt.set_global(realm, AtomId::ARRAY_BUFFER, buf_ctor_val);

    // SharedArrayBuffer
    let sab_proto = rt.realms[realm.0 as usize].shared_array_buffer_proto;
    define_method_with_length(rt, sab_proto, "slice", sab_slice, 2);
    define_method_with_length(rt, sab_proto, "grow", sab_grow, 1);
    define_accessor_getter(
        rt,
        sab_proto,
        AtomId::BYTE_LENGTH.into(),
        "get byteLength",
        sab_byte_length_getter,
    );
    define_accessor_getter(
        rt,
        sab_proto,
        max_atom.into(),
        "get maxByteLength",
        sab_max_byte_length_getter,
    );
    let growable_atom = rt.intern("growable");
    define_accessor_getter(
        rt,
        sab_proto,
        growable_atom.into(),
        "get growable",
        sab_growable_getter,
    );
    let sab_tag = rt.alloc_string_value("SharedArrayBuffer");
    rt.heap.set_own_property_with_flags(
        sab_proto,
        SymbolId::TO_STRING_TAG.into(),
        sab_tag,
        PropertyFlags(PropertyFlags::CONFIGURABLE),
    );
    let sab_atom = rt.intern("SharedArrayBuffer");
    let sab_ctor = rt
        .heap
        .register_native_ctor(sab_atom, ctor_shared_array_buffer);
    let sab_ctor_val = JsValue::from_native_fn(sab_ctor);
    let sab_backing = rt.heap.ensure_native_backing_object(sab_ctor, obj_proto);
    rt.heap.set_own_property_with_flags(
        sab_backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(sab_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.set_global(realm, sab_atom, sab_ctor_val);

    // Shared TypedArray prototype methods
    define_method(rt, ta_proto, "set", ta_set);
    define_method(rt, ta_proto, "subarray", ta_subarray);
    define_method(rt, ta_proto, "fill", ta_fill);
    define_method(rt, ta_proto, "slice", ta_slice);
    define_method(rt, ta_proto, "map", ta_map);
    define_method(rt, ta_proto, "forEach", ta_for_each);
    define_method(rt, ta_proto, "indexOf", ta_index_of);
    define_method(rt, ta_proto, "includes", ta_includes);
    define_method(rt, ta_proto, "join", ta_join);
    define_method(rt, ta_proto, "toString", ta_to_string);
    define_method(rt, ta_proto, "reverse", ta_reverse);
    define_method(rt, ta_proto, "reduce", ta_reduce);
    define_method(rt, ta_proto, "reduceRight", ta_reduce_right);
    define_method(rt, ta_proto, "filter", ta_filter);
    define_method(rt, ta_proto, "sort", ta_sort);
    define_method(rt, ta_proto, "every", ta_every);
    define_method(rt, ta_proto, "some", ta_some);
    define_method(rt, ta_proto, "find", ta_find);
    define_method(rt, ta_proto, "findIndex", ta_find_index);
    define_method(rt, ta_proto, "findLast", ta_find_last);
    define_method(rt, ta_proto, "findLastIndex", ta_find_last_index);
    define_method(rt, ta_proto, "copyWithin", ta_copy_within);
    define_method(rt, ta_proto, "at", ta_at);
    define_method_with_length(rt, ta_proto, "lastIndexOf", ta_last_index_of, 1);
    define_method_with_length(rt, ta_proto, "toReversed", ta_to_reversed, 0);
    define_method_with_length(rt, ta_proto, "toSorted", ta_to_sorted, 1);
    define_method_with_length(rt, ta_proto, "with", ta_with, 2);
    define_method(rt, ta_proto, "keys", ta_keys);
    define_method(rt, ta_proto, "values", ta_values);
    define_method(rt, ta_proto, "entries", ta_entries);
    let ta_iter_fn = rt.heap.register_native_fn(AtomId::ITERATOR, ta_iterator);
    rt.heap.set_own_property_with_flags(
        ta_proto,
        SymbolId::ITERATOR.into(),
        JsValue::from_native_fn(ta_iter_fn),
        PropertyFlags::BUILTIN_METHOD,
    );

    define_accessor_getter(
        rt,
        ta_proto,
        AtomId::LENGTH.into(),
        "get length",
        ta_length_getter,
    );
    define_accessor_getter(
        rt,
        ta_proto,
        AtomId::BYTE_LENGTH.into(),
        "get byteLength",
        ta_byte_length_getter,
    );
    define_accessor_getter(
        rt,
        ta_proto,
        AtomId::BYTE_OFFSET.into(),
        "get byteOffset",
        ta_byte_offset_getter,
    );
    define_accessor_getter(
        rt,
        ta_proto,
        AtomId::BUFFER.into(),
        "get buffer",
        ta_buffer_getter,
    );
    define_accessor_getter(
        rt,
        ta_proto,
        SymbolId::TO_STRING_TAG.into(),
        "get [Symbol.toStringTag]",
        ta_to_string_tag_getter,
    );

    // %TypedArray% intrinsic constructor (not exposed as a global).
    let ta_ctor_atom = rt.intern("TypedArray");
    let ta_ctor = rt.heap.register_native_ctor(ta_ctor_atom, ctor_typed_array);
    let ta_ctor_val = JsValue::from_native_fn(ta_ctor);
    let ta_ctor_backing = rt.heap.ensure_native_backing_object(ta_ctor, obj_proto);
    rt.heap.set_own_property_with_flags(
        ta_ctor_backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(ta_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        ta_proto,
        AtomId::CONSTRUCTOR.into(),
        ta_ctor_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    define_method_with_length(rt, ta_ctor_backing, "from", static_from, 1);
    define_method_with_length(rt, ta_ctor_backing, "of", static_of, 0);

    let specs: [(&str, i32, NativeFn, usize); 11] = [
        ("Int8Array", 1, ctor_int8, 0),
        ("Uint8Array", 1, ctor_uint8, 1),
        ("Uint8ClampedArray", 1, ctor_uint8_clamped, 2),
        ("Int16Array", 2, ctor_int16, 3),
        ("Uint16Array", 2, ctor_uint16, 4),
        ("Int32Array", 4, ctor_int32, 5),
        ("Uint32Array", 4, ctor_uint32, 6),
        ("Float32Array", 4, ctor_float32, 7),
        ("Float64Array", 8, ctor_float64, 8),
        ("BigInt64Array", 8, ctor_bigint64, 9),
        ("BigUint64Array", 8, ctor_biguint64, 10),
    ];
    for (name, bpe, ctor, proto_index) in specs {
        install_ta_ctor(
            rt,
            realm,
            obj_proto,
            ta_ctor_backing,
            ta_protos[proto_index],
            proto_index,
            name,
            bpe,
            ctor,
        );
    }

    // DataView
    define_accessor_getter(
        rt,
        dv_proto,
        AtomId::BUFFER.into(),
        "get buffer",
        dv_buffer_getter,
    );
    define_accessor_getter(
        rt,
        dv_proto,
        AtomId::BYTE_LENGTH.into(),
        "get byteLength",
        dv_byte_length_getter,
    );
    define_accessor_getter(
        rt,
        dv_proto,
        AtomId::BYTE_OFFSET.into(),
        "get byteOffset",
        dv_byte_offset_getter,
    );
    let dv_tag = rt.alloc_string_value("DataView");
    rt.heap.set_own_property_with_flags(
        dv_proto,
        SymbolId::TO_STRING_TAG.into(),
        dv_tag,
        PropertyFlags(PropertyFlags::CONFIGURABLE),
    );
    define_method(rt, dv_proto, "getInt8", dv_get_i8);
    define_method(rt, dv_proto, "setInt8", dv_set_i8);
    define_method(rt, dv_proto, "getUint8", dv_get_u8);
    define_method(rt, dv_proto, "setUint8", dv_set_u8);
    define_method(rt, dv_proto, "getInt16", dv_get_i16);
    define_method(rt, dv_proto, "setInt16", dv_set_i16);
    define_method(rt, dv_proto, "getUint16", dv_get_u16);
    define_method(rt, dv_proto, "setUint16", dv_set_u16);
    define_method(rt, dv_proto, "getInt32", dv_get_i32);
    define_method(rt, dv_proto, "setInt32", dv_set_i32);
    define_method(rt, dv_proto, "getUint32", dv_get_u32);
    define_method(rt, dv_proto, "setUint32", dv_set_u32);
    define_method(rt, dv_proto, "getFloat32", dv_get_f32);
    define_method(rt, dv_proto, "setFloat32", dv_set_f32);
    define_method(rt, dv_proto, "getFloat64", dv_get_f64);
    define_method(rt, dv_proto, "setFloat64", dv_set_f64);
    define_method(rt, dv_proto, "getBigInt64", dv_get_bi64);
    define_method(rt, dv_proto, "setBigInt64", dv_set_bi64);
    define_method(rt, dv_proto, "getBigUint64", dv_get_bu64);
    define_method(rt, dv_proto, "setBigUint64", dv_set_bu64);

    let dv_atom = rt.intern("DataView");
    let dv_ctor = rt.heap.register_native_ctor(dv_atom, ctor_data_view);
    let dv_backing = rt.heap.ensure_native_backing_object(dv_ctor, obj_proto);
    rt.heap.set_own_property_with_flags(
        dv_backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(dv_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.set_global(realm, dv_atom, JsValue::from_native_fn(dv_ctor));
}

#[allow(clippy::too_many_arguments)]
fn install_ta_ctor(
    rt: &mut Runtime,
    realm: RealmId,
    obj_proto: ObjectId,
    ta_ctor_backing: ObjectId,
    ta_proto: ObjectId,
    proto_index: usize,
    name: &str,
    bpe: i32,
    ctor: NativeFn,
) {
    let atom = rt.intern(name);
    let ctor_id = rt.heap.register_native_ctor(atom, ctor);
    let ctor_val = JsValue::from_native_fn(ctor_id);
    let backing = rt.heap.ensure_native_backing_object(ctor_id, obj_proto);
    rt.heap.set_object_prototype(backing, Some(ta_ctor_backing));
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(ta_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    let bpe_atom = rt.intern("BYTES_PER_ELEMENT");
    rt.heap.set_own_property_with_flags(
        backing,
        bpe_atom.into(),
        JsValue::from_int32(bpe),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        ta_proto,
        AtomId::CONSTRUCTOR.into(),
        ctor_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    rt.heap.set_own_property_with_flags(
        ta_proto,
        bpe_atom.into(),
        JsValue::from_int32(bpe),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.realms[realm.0 as usize].typed_array_protos[proto_index] = ta_proto;
    rt.set_global(realm, atom, ctor_val);
}

fn define_accessor_getter(
    rt: &mut Runtime,
    obj: ObjectId,
    key: PropKey,
    name: &str,
    func: NativeFn,
) {
    let atom = rt.atoms.intern(name);
    let getter = rt.heap.register_native_fn(atom, func);
    rt.heap.define_accessor_with_flags(
        obj,
        key,
        Some(JsValue::from_native_fn(getter)),
        None,
        PropertyFlags(PropertyFlags::CONFIGURABLE),
    );
}

fn ctor_typed_array(
    _rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Err(VmError::TypeError(
        "Abstract class TypedArray not directly constructable".into(),
    ))
}

fn require_ta_record(rt: &Runtime, this: JsValue, name: &str) -> Result<TypedArrayRecord, VmError> {
    let obj_id = this
        .as_object()
        .ok_or_else(|| VmError::TypeError(format!("TypedArray.{name} called on non-TypedArray")))?;
    get_typed_array(rt, obj_id)
        .ok_or_else(|| VmError::TypeError(format!("TypedArray.{name} called on non-TypedArray")))
}

pub(crate) fn ta_effective_length(rt: &Runtime, rec: &TypedArrayRecord) -> usize {
    let buf = rt.heap.buffers.get(rec.buffer_id.0);
    if buf.detached {
        return 0;
    }
    let es = rec.kind.elem_size();
    let blen = buf.bytes.len();
    if rec.length_tracking {
        if rec.byte_offset > blen {
            0
        } else {
            (blen - rec.byte_offset) / es
        }
    } else {
        match rec
            .length
            .checked_mul(es)
            .and_then(|n| rec.byte_offset.checked_add(n))
        {
            Some(end) if end <= blen => rec.length,
            _ => 0,
        }
    }
}

fn ta_view_in_bounds(rt: &Runtime, rec: &TypedArrayRecord) -> bool {
    let buf = rt.heap.buffers.get(rec.buffer_id.0);
    if buf.detached {
        return false;
    }
    let es = rec.kind.elem_size();
    let blen = buf.bytes.len();
    if rec.length_tracking {
        rec.byte_offset <= blen
    } else {
        rec.length
            .checked_mul(es)
            .and_then(|n| rec.byte_offset.checked_add(n))
            .is_some_and(|end| end <= blen)
    }
}

fn ta_validate_length(rt: &Runtime, rec: &TypedArrayRecord, name: &str) -> Result<usize, VmError> {
    let buf = rt.heap.buffers.get(rec.buffer_id.0);
    if buf.detached {
        return Err(VmError::TypeError(format!(
            "TypedArray.{name} called on a detached ArrayBuffer"
        )));
    }
    let es = rec.kind.elem_size();
    let blen = buf.bytes.len();
    if rec.length_tracking {
        if rec.byte_offset > blen {
            return Err(VmError::TypeError(format!(
                "TypedArray.{name} view is out of bounds"
            )));
        }
        Ok((blen - rec.byte_offset) / es)
    } else {
        let end = rec
            .length
            .checked_mul(es)
            .and_then(|n| rec.byte_offset.checked_add(n));
        match end {
            Some(end) if end <= blen => Ok(rec.length),
            _ => Err(VmError::TypeError(format!(
                "TypedArray.{name} view is out of bounds"
            ))),
        }
    }
}

fn ta_length_getter(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta_record(rt, this, "length")?;
    Ok(JsValue::from_number(ta_effective_length(rt, &rec) as f64))
}

fn ta_byte_length_getter(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta_record(rt, this, "byteLength")?;
    Ok(JsValue::from_number(
        (ta_effective_length(rt, &rec) * rec.kind.elem_size()) as f64,
    ))
}

fn ta_byte_offset_getter(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta_record(rt, this, "byteOffset")?;
    let offset = if ta_view_in_bounds(rt, &rec) {
        rec.byte_offset
    } else {
        0
    };
    Ok(JsValue::from_number(offset as f64))
}

fn ta_buffer_getter(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta_record(rt, this, "buffer")?;
    Ok(JsValue::from_object(rec.buffer_obj))
}

fn ta_to_string_tag_getter(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Ok(JsValue::UNDEFINED);
    };
    let Some(rec) = get_typed_array(rt, obj_id) else {
        return Ok(JsValue::UNDEFINED);
    };
    Ok(rt.alloc_string_value(rec.kind.name()))
}

fn array_buffer_id(rt: &Runtime, this: JsValue, name: &str) -> Result<BufferId, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(format!(
            "ArrayBuffer.prototype.{name} called on non-ArrayBuffer"
        )));
    };
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex != ObjectRecord::NO_EXOTIC {
        if let ExoticData::ArrayBuffer(b) = rt.heap.exotics.get(ex) {
            return Ok(*b);
        }
    }
    Err(VmError::TypeError(format!(
        "ArrayBuffer.prototype.{name} called on non-ArrayBuffer"
    )))
}

fn shared_buffer_id(rt: &Runtime, this: JsValue, name: &str) -> Result<BufferId, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(format!(
            "SharedArrayBuffer.prototype.{name} called on non-SharedArrayBuffer"
        )));
    };
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex != ObjectRecord::NO_EXOTIC {
        if let ExoticData::SharedArrayBuffer(b) = rt.heap.exotics.get(ex) {
            return Ok(*b);
        }
    }
    Err(VmError::TypeError(format!(
        "SharedArrayBuffer.prototype.{name} called on non-SharedArrayBuffer"
    )))
}

fn to_index_value(value: JsValue, message: &str) -> Result<usize, VmError> {
    let f = value.to_number_lossy();
    if f.is_nan() {
        return Ok(0);
    }
    if !f.is_finite() || f < 0.0 {
        return Err(VmError::RangeError(message.into()));
    }
    let t = f.trunc();
    if t > usize::MAX as f64 {
        return Err(VmError::RangeError(message.into()));
    }
    let n = t as usize;
    if n > crate::vm::MAX_SINGLE_ALLOC_BYTES {
        return Err(VmError::RangeError(message.into()));
    }
    Ok(n)
}

fn buf_byte_length_getter(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let buf_id = array_buffer_id(rt, this, "byteLength")?;
    let len = rt.heap.buffers.get(buf_id.0).current_len();
    Ok(JsValue::from_number(len as f64))
}

fn buf_max_byte_length_getter(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let buf_id = array_buffer_id(rt, this, "maxByteLength")?;
    let buf = rt.heap.buffers.get(buf_id.0);
    let len = if buf.detached {
        0
    } else {
        buf.max_byte_len.unwrap_or(buf.bytes.len())
    };
    Ok(JsValue::from_number(len as f64))
}

fn buf_resizable_getter(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let buf_id = array_buffer_id(rt, this, "resizable")?;
    let resizable = rt.heap.buffers.get(buf_id.0).max_byte_len.is_some();
    Ok(JsValue::from_bool(resizable))
}

fn buf_detached_getter(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let buf_id = array_buffer_id(rt, this, "detached")?;
    Ok(JsValue::from_bool(rt.heap.buffers.get(buf_id.0).detached))
}

fn sab_byte_length_getter(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let buf_id = shared_buffer_id(rt, this, "byteLength")?;
    let len = rt.heap.buffers.get(buf_id.0).bytes.len();
    Ok(JsValue::from_number(len as f64))
}

fn sab_max_byte_length_getter(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let buf_id = shared_buffer_id(rt, this, "maxByteLength")?;
    let buf = rt.heap.buffers.get(buf_id.0);
    let len = buf.max_byte_len.unwrap_or(buf.bytes.len());
    Ok(JsValue::from_number(len as f64))
}

fn sab_growable_getter(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let buf_id = shared_buffer_id(rt, this, "growable")?;
    Ok(JsValue::from_bool(
        rt.heap.buffers.get(buf_id.0).max_byte_len.is_some(),
    ))
}

pub fn get_typed_array(rt: &Runtime, obj_id: ObjectId) -> Option<TypedArrayRecord> {
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex == ObjectRecord::NO_EXOTIC {
        return None;
    }
    match rt.heap.exotics.get(ex) {
        ExoticData::TypedArray(rec) => Some(*rec),
        _ => None,
    }
}

fn relative_index(raw: f64, len: usize) -> usize {
    if raw.is_nan() {
        return 0;
    }
    let n = raw.trunc();
    if n < 0.0 {
        let r = len as f64 + n;
        if r <= 0.0 {
            0
        } else if r >= len as f64 {
            len
        } else {
            r as usize
        }
    } else if n >= len as f64 {
        len
    } else {
        n as usize
    }
}

#[inline]
fn clamp_u8(n: f64) -> u8 {
    if n.is_nan() || n <= 0.0 {
        return 0;
    }
    if n >= 255.0 {
        return 255;
    }
    let f = n.floor();
    if f + 0.5 < n {
        (f + 1.0) as u8
    } else if n < f + 0.5 || (f as u64).is_multiple_of(2) {
        f as u8
    } else {
        (f + 1.0) as u8
    }
}

pub fn read_ta_elem_mut(rt: &mut Runtime, rec: TypedArrayRecord, idx: usize) -> JsValue {
    if idx >= ta_effective_length(rt, &rec) {
        return JsValue::UNDEFINED;
    }
    let pos = rec.byte_offset + idx * rec.kind.elem_size();
    match rec.kind {
        TypedArrayKind::BigInt64 => {
            let buf = rt.heap.buffers.get(rec.buffer_id.0);
            let bytes = [
                buf[pos],
                buf[pos + 1],
                buf[pos + 2],
                buf[pos + 3],
                buf[pos + 4],
                buf[pos + 5],
                buf[pos + 6],
                buf[pos + 7],
            ];
            let v = i64::from_le_bytes(bytes);
            rt.alloc_bigint_value(JsBigInt::from_i64(v))
        }
        TypedArrayKind::BigUint64 => {
            let buf = rt.heap.buffers.get(rec.buffer_id.0);
            let bytes = [
                buf[pos],
                buf[pos + 1],
                buf[pos + 2],
                buf[pos + 3],
                buf[pos + 4],
                buf[pos + 5],
                buf[pos + 6],
                buf[pos + 7],
            ];
            let v = u64::from_le_bytes(bytes);
            rt.alloc_bigint_value(JsBigInt::from_u64(v))
        }
        _ => read_ta_elem(rt, rec, idx),
    }
}

pub fn read_ta_elem(rt: &Runtime, rec: TypedArrayRecord, idx: usize) -> JsValue {
    if idx >= ta_effective_length(rt, &rec) {
        return JsValue::UNDEFINED;
    }
    let buf = rt.heap.buffers.get(rec.buffer_id.0);
    let pos = rec.byte_offset + idx * rec.kind.elem_size();
    match rec.kind {
        TypedArrayKind::Int8 => JsValue::from_int32(buf[pos] as i8 as i32),
        TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped => {
            JsValue::from_int32(buf[pos] as i32)
        }
        TypedArrayKind::Int16 => {
            JsValue::from_int32(i16::from_le_bytes([buf[pos], buf[pos + 1]]) as i32)
        }
        TypedArrayKind::Uint16 => {
            JsValue::from_int32(u16::from_le_bytes([buf[pos], buf[pos + 1]]) as i32)
        }
        TypedArrayKind::Int32 => JsValue::from_int32(i32::from_le_bytes([
            buf[pos],
            buf[pos + 1],
            buf[pos + 2],
            buf[pos + 3],
        ])),
        TypedArrayKind::Uint32 => JsValue::from_number(u32::from_le_bytes([
            buf[pos],
            buf[pos + 1],
            buf[pos + 2],
            buf[pos + 3],
        ]) as f64),
        TypedArrayKind::Float32 => JsValue::from_number(f32::from_le_bytes([
            buf[pos],
            buf[pos + 1],
            buf[pos + 2],
            buf[pos + 3],
        ]) as f64),
        TypedArrayKind::Float64 => JsValue::from_number(f64::from_le_bytes([
            buf[pos],
            buf[pos + 1],
            buf[pos + 2],
            buf[pos + 3],
            buf[pos + 4],
            buf[pos + 5],
            buf[pos + 6],
            buf[pos + 7],
        ])),
        TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64 => JsValue::UNDEFINED,
    }
}

pub fn write_ta_elem(rt: &mut Runtime, rec: TypedArrayRecord, idx: usize, val: JsValue) {
    if idx >= ta_effective_length(rt, &rec) {
        return;
    }
    let pos = rec.byte_offset + idx * rec.kind.elem_size();
    match rec.kind {
        TypedArrayKind::BigInt64 => {
            let v = if let Some(bi) = val.as_bigint() {
                rt.heap.bigints.get(bi.0).to_i64_wrapping()
            } else {
                val.to_number_lossy() as i64
            };
            rt.heap.buffers.get_mut(rec.buffer_id.0)[pos..pos + 8]
                .copy_from_slice(&v.to_le_bytes());
        }
        TypedArrayKind::BigUint64 => {
            let v = if let Some(bi) = val.as_bigint() {
                rt.heap.bigints.get(bi.0).to_u64_wrapping()
            } else {
                val.to_number_lossy() as u64
            };
            rt.heap.buffers.get_mut(rec.buffer_id.0)[pos..pos + 8]
                .copy_from_slice(&v.to_le_bytes());
        }
        TypedArrayKind::Int8 => {
            let n = val.to_number_lossy();
            rt.heap.buffers.get_mut(rec.buffer_id.0)[pos] = n as i64 as i8 as u8;
        }
        TypedArrayKind::Uint8 => {
            let n = val.to_number_lossy();
            rt.heap.buffers.get_mut(rec.buffer_id.0)[pos] = n as i64 as u8;
        }
        TypedArrayKind::Uint8Clamped => {
            let n = val.to_number_lossy();
            rt.heap.buffers.get_mut(rec.buffer_id.0)[pos] = clamp_u8(n);
        }
        TypedArrayKind::Int16 => {
            let n = val.to_number_lossy();
            let bytes = (n as i64 as i16).to_le_bytes();
            rt.heap.buffers.get_mut(rec.buffer_id.0)[pos..pos + 2].copy_from_slice(&bytes);
        }
        TypedArrayKind::Uint16 => {
            let n = val.to_number_lossy();
            let bytes = (n as i64 as u16).to_le_bytes();
            rt.heap.buffers.get_mut(rec.buffer_id.0)[pos..pos + 2].copy_from_slice(&bytes);
        }
        TypedArrayKind::Int32 => {
            let n = val.to_number_lossy();
            let bytes = (n as i64 as i32).to_le_bytes();
            rt.heap.buffers.get_mut(rec.buffer_id.0)[pos..pos + 4].copy_from_slice(&bytes);
        }
        TypedArrayKind::Uint32 => {
            let n = val.to_number_lossy();
            let bytes = (n as i64 as u32).to_le_bytes();
            rt.heap.buffers.get_mut(rec.buffer_id.0)[pos..pos + 4].copy_from_slice(&bytes);
        }
        TypedArrayKind::Float32 => {
            let n = val.to_number_lossy() as f32;
            let bytes = n.to_le_bytes();
            rt.heap.buffers.get_mut(rec.buffer_id.0)[pos..pos + 4].copy_from_slice(&bytes);
        }
        TypedArrayKind::Float64 => {
            let n = val.to_number_lossy();
            let bytes = n.to_le_bytes();
            rt.heap.buffers.get_mut(rec.buffer_id.0)[pos..pos + 8].copy_from_slice(&bytes);
        }
    }
}

pub(crate) fn alloc_buffer_with(
    rt: &mut Runtime,
    realm: RealmId,
    bytes: Vec<u8>,
    max_byte_len: Option<usize>,
    shared: bool,
) -> Result<(ObjectId, BufferId), VmError> {
    let byte_len = bytes.len();
    let max_len = max_byte_len.unwrap_or(byte_len);
    if byte_len > crate::vm::MAX_SINGLE_ALLOC_BYTES || max_len > crate::vm::MAX_SINGLE_ALLOC_BYTES {
        return Err(VmError::RangeError("Invalid array buffer length".into()));
    }
    rt.ensure_heap_bytes(byte_len.saturating_add(32))?;
    rt.gc_safepoint()?;
    let data = if shared {
        BufferData::shared(bytes, max_byte_len)
    } else if let Some(max) = max_byte_len {
        BufferData::resizable(bytes, max)
    } else {
        BufferData::fixed(bytes)
    };
    let buf_id = rt.heap.alloc_buffer_data(data);
    let (proto, exotic) = if shared {
        (
            rt.realms[realm.0 as usize].shared_array_buffer_proto,
            ExoticData::SharedArrayBuffer(buf_id),
        )
    } else {
        (
            rt.realms[realm.0 as usize].array_buffer_proto,
            ExoticData::ArrayBuffer(buf_id),
        )
    };
    let obj = rt.heap.alloc_object_with_exotic(Some(proto), exotic);
    Ok((obj, buf_id))
}

fn alloc_zeroed_bytes(byte_len: usize) -> Result<Vec<u8>, VmError> {
    if byte_len > crate::vm::MAX_SINGLE_ALLOC_BYTES {
        return Err(VmError::RangeError("Invalid ArrayBuffer length".into()));
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(byte_len)
        .map_err(|_| VmError::OutOfMemory)?;
    bytes.resize(byte_len, 0);
    Ok(bytes)
}

pub(crate) fn alloc_buffer_obj(
    rt: &mut Runtime,
    realm: RealmId,
    byte_len: usize,
) -> Result<(ObjectId, BufferId), VmError> {
    let bytes = alloc_zeroed_bytes(byte_len)?;
    alloc_buffer_with(rt, realm, bytes, None, false)
}

pub(crate) fn wrap_ta(rt: &mut Runtime, realm: RealmId, rec: TypedArrayRecord) -> ObjectId {
    let proto = rt.realms[realm.0 as usize].typed_array_protos[rec.kind.index()];
    rt.heap
        .alloc_object_with_exotic(Some(proto), ExoticData::TypedArray(rec))
}

fn buf_is_view(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(obj_id) = args.first().copied().and_then(|v| v.as_object()) else {
        return Ok(JsValue::FALSE);
    };
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex == ObjectRecord::NO_EXOTIC {
        return Ok(JsValue::FALSE);
    }
    let is_view = matches!(
        rt.heap.exotics.get(ex),
        ExoticData::TypedArray(_) | ExoticData::DataView { .. }
    );
    Ok(JsValue::from_bool(is_view))
}

fn array_buffer_length_arg(args: &[JsValue]) -> Result<usize, VmError> {
    let len = args.first().map(|v| v.to_number_lossy()).unwrap_or(0.0);
    if !len.is_finite() || len < 0.0 {
        return Err(VmError::RangeError("invalid ArrayBuffer length".into()));
    }
    let len = len.trunc();
    if len > crate::vm::MAX_SINGLE_ALLOC_BYTES as f64 {
        return Err(VmError::RangeError("Invalid ArrayBuffer length".into()));
    }
    Ok(len as usize)
}

fn array_buffer_max_option(
    rt: &mut Runtime,
    realm: RealmId,
    opts: Option<&JsValue>,
    byte_len: usize,
) -> Result<Option<usize>, VmError> {
    let Some(&opts) = opts else {
        return Ok(None);
    };
    let Some(opts_obj) = opts.as_object() else {
        return Ok(None);
    };
    let key = rt.intern("maxByteLength");
    let max_val = rt.get_object_prop_with_getter(realm, opts_obj, key.into())?;
    if max_val.is_undefined() {
        return Ok(None);
    }
    let max = to_index_value(max_val, "Invalid array buffer max length")?;
    if max < byte_len {
        return Err(VmError::RangeError(
            "Invalid array buffer max length".into(),
        ));
    }
    Ok(Some(max))
}

fn ctor_array_buffer(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let byte_len = array_buffer_length_arg(args)?;
    let max_byte_len = array_buffer_max_option(rt, realm, args.get(1), byte_len)?;
    let bytes = alloc_zeroed_bytes(byte_len)?;
    let (obj, _) = alloc_buffer_with(rt, realm, bytes, max_byte_len, false)?;
    Ok(JsValue::from_object(obj))
}

fn ctor_shared_array_buffer(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if !rt.is_native_construct_call() {
        return Err(VmError::TypeError(
            "Constructor SharedArrayBuffer requires 'new'".into(),
        ));
    }
    let byte_len = array_buffer_length_arg(args)?;
    let max_byte_len = array_buffer_max_option(rt, realm, args.get(1), byte_len)?;
    let bytes = alloc_zeroed_bytes(byte_len)?;
    let (obj, _) = alloc_buffer_with(rt, realm, bytes, max_byte_len, true)?;
    Ok(JsValue::from_object(obj))
}

fn buf_slice(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let buf_id = array_buffer_id(rt, this, "slice")?;
    let (len, detached) = {
        let buf = rt.heap.buffers.get(buf_id.0);
        (buf.bytes.len(), buf.detached)
    };
    if detached {
        return Err(VmError::TypeError(
            "Cannot perform ArrayBuffer.prototype.slice on a detached ArrayBuffer".into(),
        ));
    }
    let start = relative_index(
        args.first().map(|v| v.to_number_lossy()).unwrap_or(0.0),
        len,
    );
    let end = args
        .get(1)
        .filter(|v| !v.is_undefined())
        .map(|v| relative_index(v.to_number_lossy(), len))
        .unwrap_or(len);
    let slice_len = end.saturating_sub(start);
    if slice_len > 0 {
        rt.ensure_heap_bytes(slice_len)?;
    }
    let (new_obj, new_buf) = alloc_buffer_obj(rt, realm, slice_len)?;
    let mut copied = 0usize;
    while copied < slice_len {
        rt.tick_work()?;
        let chunk = (slice_len - copied).min(1024);
        let src_start = start + copied;
        let chunk_bytes = rt.heap.buffers.get(buf_id.0)[src_start..src_start + chunk].to_vec();
        rt.heap.buffers.get_mut(new_buf.0)[copied..copied + chunk].copy_from_slice(&chunk_bytes);
        copied += chunk;
    }
    Ok(JsValue::from_object(new_obj))
}

fn sab_slice(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let buf_id = shared_buffer_id(rt, this, "slice")?;
    let len = rt.heap.buffers.get(buf_id.0).bytes.len();
    let start = relative_index(
        args.first().map(|v| v.to_number_lossy()).unwrap_or(0.0),
        len,
    );
    let end = args
        .get(1)
        .filter(|v| !v.is_undefined())
        .map(|v| relative_index(v.to_number_lossy(), len))
        .unwrap_or(len);
    let slice_len = end.saturating_sub(start);
    let mut bytes = alloc_zeroed_bytes(slice_len)?;
    let mut copied = 0usize;
    while copied < slice_len {
        rt.tick_work()?;
        let chunk = (slice_len - copied).min(1024);
        let src_start = start + copied;
        let chunk_bytes = rt.heap.buffers.get(buf_id.0)[src_start..src_start + chunk].to_vec();
        bytes[copied..copied + chunk].copy_from_slice(&chunk_bytes);
        copied += chunk;
    }
    let (new_obj, _) = alloc_buffer_with(rt, realm, bytes, None, true)?;
    Ok(JsValue::from_object(new_obj))
}

fn buf_resize(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let buf_id = array_buffer_id(rt, this, "resize")?;
    let (detached, max_byte_len, old_len) = {
        let buf = rt.heap.buffers.get(buf_id.0);
        (buf.detached, buf.max_byte_len, buf.bytes.len())
    };
    if detached {
        return Err(VmError::TypeError(
            "Cannot perform ArrayBuffer.prototype.resize on a detached ArrayBuffer".into(),
        ));
    }
    let Some(max_byte_len) = max_byte_len else {
        return Err(VmError::TypeError("ArrayBuffer is not resizable".into()));
    };
    let new_len = to_index_value(
        args.first().copied().unwrap_or(JsValue::UNDEFINED),
        "Invalid array buffer length",
    )?;
    if new_len > max_byte_len {
        return Err(VmError::RangeError("Invalid array buffer length".into()));
    }
    if new_len > old_len {
        let extra = new_len - old_len;
        rt.ensure_heap_bytes(extra)?;
        rt.heap
            .buffers
            .get_mut(buf_id.0)
            .bytes
            .try_reserve(extra)
            .map_err(|_| VmError::OutOfMemory)?;
    }
    rt.heap.buffers.get_mut(buf_id.0).bytes.resize(new_len, 0);
    Ok(JsValue::UNDEFINED)
}

fn buf_transfer_common(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
    fixed_target: bool,
) -> Result<JsValue, VmError> {
    let name = if fixed_target {
        "transferToFixedLength"
    } else {
        "transfer"
    };
    let buf_id = array_buffer_id(rt, this, name)?;
    let (detached, old_len, old_max, old_bytes) = {
        let buf = rt.heap.buffers.get(buf_id.0);
        (
            buf.detached,
            buf.bytes.len(),
            buf.max_byte_len,
            buf.bytes.clone(),
        )
    };
    if detached {
        return Err(VmError::TypeError(format!(
            "Cannot perform ArrayBuffer.prototype.{name} on a detached ArrayBuffer"
        )));
    }
    let new_len = match args.first() {
        Some(&v) if !v.is_undefined() => to_index_value(v, "Invalid array buffer length")?,
        _ => old_len,
    };
    let new_max = if fixed_target { None } else { old_max };
    if let Some(max) = new_max {
        if new_len > max {
            return Err(VmError::RangeError("Invalid array buffer length".into()));
        }
    }
    let mut bytes = alloc_zeroed_bytes(new_len)?;
    let copy_len = old_len.min(new_len);
    let mut copied = 0usize;
    while copied < copy_len {
        rt.tick_work()?;
        let chunk = (copy_len - copied).min(1024);
        bytes[copied..copied + chunk].copy_from_slice(&old_bytes[copied..copied + chunk]);
        copied += chunk;
    }
    let (new_obj, _) = alloc_buffer_with(rt, realm, bytes, new_max, false)?;
    let old = rt.heap.buffers.get_mut(buf_id.0);
    old.bytes.clear();
    old.detached = true;
    Ok(JsValue::from_object(new_obj))
}

fn buf_transfer(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    buf_transfer_common(rt, realm, this, args, false)
}

fn buf_transfer_fixed(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    buf_transfer_common(rt, realm, this, args, true)
}

fn sab_grow(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let buf_id = shared_buffer_id(rt, this, "grow")?;
    let (max_byte_len, old_len) = {
        let buf = rt.heap.buffers.get(buf_id.0);
        (buf.max_byte_len, buf.bytes.len())
    };
    let Some(max_byte_len) = max_byte_len else {
        return Err(VmError::TypeError(
            "SharedArrayBuffer is not growable".into(),
        ));
    };
    let new_len = to_index_value(
        args.first().copied().unwrap_or(JsValue::UNDEFINED),
        "Invalid shared array buffer length",
    )?;
    if new_len < old_len {
        return Err(VmError::RangeError(
            "SharedArrayBuffer cannot shrink".into(),
        ));
    }
    if new_len > max_byte_len {
        return Err(VmError::RangeError(
            "Invalid shared array buffer length".into(),
        ));
    }
    if new_len > old_len {
        let extra = new_len - old_len;
        rt.ensure_heap_bytes(extra)?;
        rt.heap
            .buffers
            .get_mut(buf_id.0)
            .bytes
            .try_reserve(extra)
            .map_err(|_| VmError::OutOfMemory)?;
    }
    rt.heap.buffers.get_mut(buf_id.0).bytes.resize(new_len, 0);
    Ok(JsValue::UNDEFINED)
}

fn make_ta(
    rt: &mut Runtime,
    realm: RealmId,
    kind: TypedArrayKind,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let first = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let elem_size = kind.elem_size();
    let (buffer_obj, buffer_id, byte_offset, length, length_tracking) =
        if let Some(obj_id) = first.as_object() {
            let ex = rt.heap.objects.get(obj_id.0).exotic;
            let buf_id = if ex != ObjectRecord::NO_EXOTIC {
                match *rt.heap.exotics.get(ex) {
                    ExoticData::ArrayBuffer(b) | ExoticData::SharedArrayBuffer(b) => Some(b),
                    _ => None,
                }
            } else {
                None
            };
            if let Some(bid) = buf_id {
                let (total_bytes, detached, resizable) = {
                    let buf = rt.heap.buffers.get(bid.0);
                    (buf.bytes.len(), buf.detached, buf.max_byte_len.is_some())
                };
                if detached {
                    return Err(VmError::TypeError(
                        "Cannot perform Construct on a detached ArrayBuffer".into(),
                    ));
                }
                let off_f = args.get(1).map(|v| v.to_number_lossy()).unwrap_or(0.0);
                let off = to_ta_index(off_f, "Start offset is outside the bounds of the buffer")?;
                if off > total_bytes {
                    return Err(VmError::RangeError(
                        "Start offset is outside the bounds of the buffer".into(),
                    ));
                }
                let (len, tracking) = match args.get(2) {
                    Some(v) if !v.is_undefined() => {
                        let len_f = v.to_number_lossy();
                        let len = to_ta_index(len_f, "Invalid typed array length")?;
                        let bytes = len.checked_mul(elem_size).ok_or_else(|| {
                            VmError::RangeError("Invalid typed array length".into())
                        })?;
                        if off.checked_add(bytes).is_none_or(|end| end > total_bytes) {
                            return Err(VmError::RangeError("Invalid typed array length".into()));
                        }
                        (len, false)
                    }
                    _ => ((total_bytes - off) / elem_size, resizable),
                };
                (obj_id, bid, off, len, tracking)
            } else {
                let (o, b) = alloc_buffer_obj(rt, realm, 0)?;
                (o, b, 0, 0, false)
            }
        } else if let Some(arr_id) = first.as_array() {
            let els = rt.heap.arrays.get(arr_id.0).elements.clone();
            let byte_len = els
                .len()
                .checked_mul(elem_size)
                .ok_or_else(|| VmError::RangeError("Invalid typed array length".into()))?;
            let (o, b) = alloc_buffer_obj(rt, realm, byte_len)?;
            let rec = TypedArrayRecord {
                kind,
                buffer_obj: o,
                buffer_id: b,
                byte_offset: 0,
                length: els.len(),
                length_tracking: false,
            };
            let mut work = 0usize;
            for (i, el) in els.into_iter().enumerate() {
                rt.work_step(&mut work)?;
                write_ta_elem(rt, rec, i, el);
            }
            (o, b, 0, rec.length, false)
        } else {
            let n_f = first.to_number_lossy();
            let n = to_ta_index(n_f, "Invalid typed array length")?;
            let byte_len = n
                .checked_mul(elem_size)
                .ok_or_else(|| VmError::RangeError("Invalid typed array length".into()))?;
            let (o, b) = alloc_buffer_obj(rt, realm, byte_len)?;
            (o, b, 0, n, false)
        };

    let rec = TypedArrayRecord {
        kind,
        buffer_obj,
        buffer_id,
        byte_offset,
        length,
        length_tracking,
    };
    Ok(JsValue::from_object(wrap_ta(rt, realm, rec)))
}

fn to_ta_index(value: f64, message: &str) -> Result<usize, VmError> {
    if value.is_nan() {
        return Ok(0);
    }
    if !value.is_finite() || value < 0.0 {
        return Err(VmError::RangeError(message.into()));
    }
    let truncated = value.trunc();
    if truncated > usize::MAX as f64 {
        return Err(VmError::RangeError(message.into()));
    }
    let n = truncated as usize;
    if n.checked_mul(8).is_none() {
        return Err(VmError::RangeError(message.into()));
    }
    Ok(n)
}

const TA_KINDS: [TypedArrayKind; 11] = [
    TypedArrayKind::Int8,
    TypedArrayKind::Uint8,
    TypedArrayKind::Uint8Clamped,
    TypedArrayKind::Int16,
    TypedArrayKind::Uint16,
    TypedArrayKind::Int32,
    TypedArrayKind::Uint32,
    TypedArrayKind::Float32,
    TypedArrayKind::Float64,
    TypedArrayKind::BigInt64,
    TypedArrayKind::BigUint64,
];

fn ta_kind_from_ctor(rt: &Runtime, realm: RealmId, ctor: JsValue) -> Option<TypedArrayKind> {
    let nf = ctor.as_native_fn()?;
    let backing = rt.heap.native_fn(nf)?.backing_object?;
    let proto_val = rt.heap.get_property(backing, AtomId::PROTOTYPE);
    let proto_id = proto_val.as_object()?;
    let protos = &rt.realms[realm.0 as usize].typed_array_protos;
    TA_KINDS
        .into_iter()
        .find(|kind| protos[kind.index()] == proto_id)
}

fn ta_convert_bigint(rt: &mut Runtime, realm: RealmId, val: JsValue) -> Result<JsValue, VmError> {
    let prim = if Runtime::is_object_like(val) {
        rt.to_primitive(realm, val, "number")?
    } else {
        val
    };
    if prim.is_bigint() {
        return Ok(prim);
    }
    if let Some(b) = prim.as_bool() {
        return Ok(rt.alloc_bigint_value(JsBigInt::from_i64(if b { 1 } else { 0 })));
    }
    if prim.is_string() {
        let s = rt.format_value(prim);
        let bi = JsBigInt::parse_str(&s).map_err(|msg| {
            if msg.contains("Maximum BigInt size") {
                VmError::RangeError(msg)
            } else {
                VmError::SyntaxError(msg)
            }
        })?;
        return Ok(rt.alloc_bigint_value(bi));
    }
    Err(VmError::TypeError(
        "Cannot convert value to a BigInt".into(),
    ))
}

fn write_ta_converted(
    rt: &mut Runtime,
    realm: RealmId,
    rec: TypedArrayRecord,
    idx: usize,
    val: JsValue,
) -> Result<(), VmError> {
    match rec.kind {
        TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64 => {
            let converted = ta_convert_bigint(rt, realm, val)?;
            let root = rt.push_root(converted);
            write_ta_elem(rt, rec, idx, converted);
            rt.pop_roots(root);
        }
        _ => {
            let n = to_number_spec(rt, realm, val)?;
            write_ta_elem(rt, rec, idx, JsValue::from_number(n));
        }
    }
    Ok(())
}

fn ta_target_for_len(
    rt: &mut Runtime,
    realm: RealmId,
    ctor: JsValue,
    kind: Option<TypedArrayKind>,
    len: usize,
) -> Result<(JsValue, TypedArrayRecord), VmError> {
    if let Some(kind) = kind {
        let byte_len = len
            .checked_mul(kind.elem_size())
            .ok_or_else(|| VmError::RangeError("Invalid typed array length".into()))?;
        let (buffer_obj, buffer_id) = alloc_buffer_obj(rt, realm, byte_len)?;
        let rec = TypedArrayRecord {
            kind,
            buffer_obj,
            buffer_id,
            byte_offset: 0,
            length: len,
            length_tracking: false,
        };
        return Ok((JsValue::from_object(wrap_ta(rt, realm, rec)), rec));
    }
    if !rt.is_constructor_value(ctor) {
        return Err(VmError::TypeError(
            "TypedArray.from/of called on a non-constructor".into(),
        ));
    }
    let obj_val = rt.construct_value(realm, ctor, &[JsValue::from_number(len as f64)])?;
    let root = rt.push_root(obj_val);
    let rec = obj_val
        .as_object()
        .and_then(|obj_id| get_typed_array(rt, obj_id))
        .ok_or_else(|| {
            VmError::TypeError("TypedArray constructor did not return a TypedArray".into())
        })?;
    let result = if rec.length < len {
        Err(VmError::TypeError(
            "TypedArray constructor returned a typed array that is too short".into(),
        ))
    } else {
        Ok((obj_val, rec))
    };
    rt.pop_roots(root);
    result
}

fn collect_ta_source(
    rt: &mut Runtime,
    realm: RealmId,
    source: JsValue,
) -> Result<Vec<JsValue>, VmError> {
    if source.is_nullish() {
        return Err(VmError::TypeError(
            "TypedArray.from source is null or undefined".into(),
        ));
    }
    if let Some(arr_id) = source.as_array() {
        return Ok(rt.heap.arrays.get(arr_id.0).elements.clone());
    }
    if source.is_string() {
        let units = crate::string::js_string_utf16(rt, source).unwrap_or_default();
        let mut out = Vec::new();
        let mut i = 0usize;
        let mut work = 0usize;
        while i < units.len() {
            rt.alloc_work_step(&mut work)?;
            let width = crate::string::next_utf16_code_point_width(&units, i);
            let v = crate::string::alloc_js_string_utf16(rt, &units[i..i + width]);
            rt.push_root(v);
            out.push(v);
            i += width;
        }
        return Ok(out);
    }
    let iter_method =
        rt.get_value_prop_with_getter_key(realm, source, SymbolId::ITERATOR.into())?;
    if !iter_method.is_nullish() {
        if !rt.is_callable_value(iter_method) {
            return Err(VmError::TypeError("value is not iterable".into()));
        }
        let iter = rt.call_value(realm, iter_method, source, &[])?;
        if !Runtime::is_object_like(iter) {
            return Err(VmError::TypeError("iterator must be an object".into()));
        }
        rt.push_root(iter);
        let mut out = Vec::new();
        let mut work = 0usize;
        loop {
            rt.alloc_work_step(&mut work)?;
            if (work & 1023) == 0 {
                rt.ensure_heap_bytes(out.len().saturating_mul(std::mem::size_of::<JsValue>()))?;
            }
            let (value, done) = rt.iterator_next(realm, iter)?;
            if done {
                break;
            }
            rt.push_root(value);
            out.push(value);
        }
        return Ok(out);
    }
    let len_val = rt.get_value_prop_with_getter_key(realm, source, AtomId::LENGTH.into())?;
    let len_num = to_number_spec(rt, realm, len_val)?;
    let max_len = crate::vm::MAX_SINGLE_ALLOC_BYTES / std::mem::size_of::<JsValue>();
    let len_f = if len_num.is_nan() || len_num <= 0.0 {
        0.0
    } else if len_num.is_infinite() {
        9_007_199_254_740_991.0
    } else {
        len_num.trunc().min(9_007_199_254_740_991.0)
    };
    if len_f > max_len as f64 {
        return Err(VmError::RangeError("Invalid typed array length".into()));
    }
    let len = len_f as usize;
    let mut out = Vec::new();
    out.try_reserve_exact(len)
        .map_err(|_| VmError::OutOfMemory)?;
    let mut work = 0usize;
    for i in 0..len {
        rt.alloc_work_step(&mut work)?;
        if (work & 1023) == 0 {
            rt.ensure_heap_bytes(out.len().saturating_mul(std::mem::size_of::<JsValue>()))?;
        }
        let key = PropKey::Atom(rt.atoms.intern(&i.to_string()));
        let v = rt.get_value_prop_with_getter_key(realm, source, key)?;
        rt.push_root(v);
        out.push(v);
    }
    Ok(out)
}

fn static_from(
    rt: &mut Runtime,
    realm: RealmId,
    this_val: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let kind = ta_kind_from_ctor(rt, realm, this_val);
    if kind.is_none() && !rt.is_constructor_value(this_val) {
        return Err(VmError::TypeError(
            "TypedArray.from called on a non-constructor".into(),
        ));
    }
    let source = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let mapfn = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let mapping = !mapfn.is_undefined();
    if mapping && !rt.is_callable_value(mapfn) {
        return Err(VmError::TypeError(
            "TypedArray.from mapfn must be a function".into(),
        ));
    }
    let this_arg = args.get(2).copied().unwrap_or(JsValue::UNDEFINED);
    let root_start = rt.roots.len();
    rt.push_root(this_val);
    rt.push_root(source);
    rt.push_root(mapfn);
    rt.push_root(this_arg);
    let result = (|| -> Result<JsValue, VmError> {
        let mut items = collect_ta_source(rt, realm, source)?;
        if mapping {
            let mut mapped = Vec::with_capacity(items.len());
            let mut work = 0usize;
            for (i, item) in items.drain(..).enumerate() {
                rt.work_step(&mut work)?;
                let res = rt.call_value(
                    realm,
                    mapfn,
                    this_arg,
                    &[item, JsValue::from_int32(i as i32)],
                )?;
                rt.push_root(res);
                mapped.push(res);
            }
            items = mapped;
        }
        let len = items.len();
        let (target_val, rec) = ta_target_for_len(rt, realm, this_val, kind, len)?;
        rt.push_root(target_val);
        let mut work = 0usize;
        for (i, item) in items.into_iter().enumerate() {
            rt.work_step(&mut work)?;
            write_ta_converted(rt, realm, rec, i, item)?;
        }
        Ok(target_val)
    })();
    rt.pop_roots(root_start);
    result
}

fn static_of(
    rt: &mut Runtime,
    realm: RealmId,
    this_val: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let kind = ta_kind_from_ctor(rt, realm, this_val);
    if kind.is_none() && !rt.is_constructor_value(this_val) {
        return Err(VmError::TypeError(
            "TypedArray.of called on a non-constructor".into(),
        ));
    }
    let root_start = rt.roots.len();
    rt.push_root(this_val);
    for &arg in args {
        rt.push_root(arg);
    }
    let result = (|| -> Result<JsValue, VmError> {
        let len = args.len();
        let (target_val, rec) = ta_target_for_len(rt, realm, this_val, kind, len)?;
        rt.push_root(target_val);
        let mut work = 0usize;
        for (i, &arg) in args.iter().enumerate() {
            rt.work_step(&mut work)?;
            write_ta_converted(rt, realm, rec, i, arg)?;
        }
        Ok(target_val)
    })();
    rt.pop_roots(root_start);
    result
}

fn ctor_int8(rt: &mut Runtime, r: RealmId, _t: JsValue, a: &[JsValue]) -> Result<JsValue, VmError> {
    make_ta(rt, r, TypedArrayKind::Int8, a)
}
fn ctor_uint8(
    rt: &mut Runtime,
    r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    make_ta(rt, r, TypedArrayKind::Uint8, a)
}
fn ctor_uint8_clamped(
    rt: &mut Runtime,
    r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    make_ta(rt, r, TypedArrayKind::Uint8Clamped, a)
}
fn ctor_int16(
    rt: &mut Runtime,
    r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    make_ta(rt, r, TypedArrayKind::Int16, a)
}
fn ctor_uint16(
    rt: &mut Runtime,
    r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    make_ta(rt, r, TypedArrayKind::Uint16, a)
}
fn ctor_int32(
    rt: &mut Runtime,
    r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    make_ta(rt, r, TypedArrayKind::Int32, a)
}
fn ctor_uint32(
    rt: &mut Runtime,
    r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    make_ta(rt, r, TypedArrayKind::Uint32, a)
}
fn ctor_float32(
    rt: &mut Runtime,
    r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    make_ta(rt, r, TypedArrayKind::Float32, a)
}
fn ctor_float64(
    rt: &mut Runtime,
    r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    make_ta(rt, r, TypedArrayKind::Float64, a)
}
fn ctor_bigint64(
    rt: &mut Runtime,
    r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    make_ta(rt, r, TypedArrayKind::BigInt64, a)
}
fn ctor_biguint64(
    rt: &mut Runtime,
    r: RealmId,
    _t: JsValue,
    a: &[JsValue],
) -> Result<JsValue, VmError> {
    make_ta(rt, r, TypedArrayKind::BigUint64, a)
}

fn require_ta(rt: &Runtime, this: JsValue, name: &str) -> Result<TypedArrayRecord, VmError> {
    let obj_id = this
        .as_object()
        .ok_or_else(|| VmError::TypeError(format!("TypedArray.{name} on non-TypedArray")))?;
    let rec = get_typed_array(rt, obj_id)
        .ok_or_else(|| VmError::TypeError(format!("TypedArray.{name} on non-TypedArray")))?;
    let len = ta_validate_length(rt, &rec, name)?;
    Ok(TypedArrayRecord { length: len, ..rec })
}

fn ta_set(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "set")?;
    let offset = args
        .get(1)
        .map(|v| v.to_number_lossy().max(0.0) as usize)
        .unwrap_or(0);
    let src = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if let Some(arr_id) = src.as_array() {
        let els = rt.heap.arrays.get(arr_id.0).elements.clone();
        if offset.saturating_add(els.len()) > rec.length {
            return Err(VmError::RangeError("offset is out of bounds".into()));
        }
        let mut work = 0usize;
        for (i, el) in els.into_iter().enumerate() {
            rt.work_step(&mut work)?;
            write_ta_elem(rt, rec, offset + i, el);
        }
    } else if let Some(src_obj) = src.as_object() {
        if let Some(mut src_rec) = get_typed_array(rt, src_obj) {
            src_rec.length = ta_validate_length(rt, &src_rec, "set")?;
            if offset.saturating_add(src_rec.length) > rec.length {
                return Err(VmError::RangeError("offset is out of bounds".into()));
            }
            if src_rec.kind == rec.kind {
                let es = rec.kind.elem_size();
                let src_start = src_rec.byte_offset;
                let src_end = src_start + src_rec.length * es;
                let bytes = rt.heap.buffers.get(src_rec.buffer_id.0)[src_start..src_end].to_vec();
                let dst_start = rec.byte_offset + offset * es;
                let mut copied = 0usize;
                while copied < bytes.len() {
                    rt.tick_work()?;
                    let chunk = (bytes.len() - copied).min(1024);
                    rt.heap.buffers.get_mut(rec.buffer_id.0)
                        [dst_start + copied..dst_start + copied + chunk]
                        .copy_from_slice(&bytes[copied..copied + chunk]);
                    copied += chunk;
                }
            } else {
                let mut els = Vec::with_capacity(src_rec.length);
                let mut work = 0usize;
                for i in 0..src_rec.length {
                    rt.work_step(&mut work)?;
                    els.push(read_ta_elem_mut(rt, src_rec, i));
                }
                for (i, el) in els.into_iter().enumerate() {
                    rt.work_step(&mut work)?;
                    write_ta_elem(rt, rec, offset + i, el);
                }
            }
        }
    }
    Ok(JsValue::UNDEFINED)
}

fn ta_subarray(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "subarray")?;
    let start = relative_index(
        args.first().map(|v| v.to_number_lossy()).unwrap_or(0.0),
        rec.length,
    );
    let end = args
        .get(1)
        .filter(|v| !v.is_undefined())
        .map(|v| relative_index(v.to_number_lossy(), rec.length))
        .unwrap_or(rec.length);
    let new_len = end.saturating_sub(start);
    let new_off = rec.byte_offset + start * rec.kind.elem_size();
    let new_rec = TypedArrayRecord {
        kind: rec.kind,
        buffer_obj: rec.buffer_obj,
        buffer_id: rec.buffer_id,
        byte_offset: new_off,
        length: new_len,
        length_tracking: false,
    };
    Ok(JsValue::from_object(wrap_ta(rt, realm, new_rec)))
}

fn ta_fill(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "fill")?;
    let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let start = relative_index(
        args.get(1).map(|v| v.to_number_lossy()).unwrap_or(0.0),
        rec.length,
    );
    let end = args
        .get(2)
        .filter(|v| !v.is_undefined())
        .map(|v| relative_index(v.to_number_lossy(), rec.length))
        .unwrap_or(rec.length);
    let mut work = 0usize;
    for i in start..end {
        rt.work_step(&mut work)?;
        write_ta_elem(rt, rec, i, val);
    }
    Ok(this)
}

fn ta_slice(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "slice")?;
    let start = relative_index(
        args.first().map(|v| v.to_number_lossy()).unwrap_or(0.0),
        rec.length,
    );
    let end = args
        .get(1)
        .filter(|v| !v.is_undefined())
        .map(|v| relative_index(v.to_number_lossy(), rec.length))
        .unwrap_or(rec.length);
    let new_len = end.saturating_sub(start);
    let es = rec.kind.elem_size();
    let byte_len = new_len
        .checked_mul(es)
        .ok_or_else(|| VmError::RangeError("Invalid typed array length".into()))?;
    let (new_obj, new_buf) = alloc_buffer_obj(rt, realm, byte_len)?;
    let mut copied = 0usize;
    while copied < byte_len {
        rt.tick_work()?;
        let chunk = (byte_len - copied).min(1024);
        let src_start = rec.byte_offset + start * es + copied;
        let chunk_bytes =
            rt.heap.buffers.get(rec.buffer_id.0)[src_start..src_start + chunk].to_vec();
        rt.heap.buffers.get_mut(new_buf.0)[copied..copied + chunk].copy_from_slice(&chunk_bytes);
        copied += chunk;
    }
    let new_rec = TypedArrayRecord {
        kind: rec.kind,
        buffer_obj: new_obj,
        buffer_id: new_buf,
        byte_offset: 0,
        length: new_len,
        length_tracking: false,
    };
    Ok(JsValue::from_object(wrap_ta(rt, realm, new_rec)))
}

fn ta_map(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "map")?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "TypedArray.map callback must be a function".into(),
        ));
    }
    let byte_len = rec
        .length
        .checked_mul(rec.kind.elem_size())
        .ok_or_else(|| VmError::RangeError("Invalid typed array length".into()))?;
    let (new_obj, new_buf) = alloc_buffer_obj(rt, realm, byte_len)?;
    let new_rec = TypedArrayRecord {
        kind: rec.kind,
        buffer_obj: new_obj,
        buffer_id: new_buf,
        byte_offset: 0,
        length: rec.length,
        length_tracking: false,
    };
    let out_obj = wrap_ta(rt, realm, new_rec);
    let root = rt.push_root(this);
    rt.push_root(cb);
    rt.push_root(JsValue::from_object(out_obj));
    let mut work = 0usize;
    for i in 0..rec.length {
        if let Err(err) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(err);
        }
        let el = read_ta_elem_mut(rt, rec, i);
        let mapped = match rt.call_value(
            realm,
            cb,
            JsValue::UNDEFINED,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(err) => {
                rt.pop_roots(root);
                return Err(err);
            }
        };
        write_ta_elem(rt, new_rec, i, mapped);
    }
    rt.pop_roots(root);
    Ok(JsValue::from_object(out_obj))
}

fn ta_for_each(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "forEach")?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "TypedArray.forEach callback must be a function".into(),
        ));
    }
    let root = rt.push_root(this);
    rt.push_root(cb);
    let mut work = 0usize;
    for i in 0..rec.length {
        if let Err(err) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(err);
        }
        let el = read_ta_elem_mut(rt, rec, i);
        if let Err(err) = rt.call_value(
            realm,
            cb,
            JsValue::UNDEFINED,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            rt.pop_roots(root);
            return Err(err);
        }
    }
    rt.pop_roots(root);
    Ok(JsValue::UNDEFINED)
}

fn ta_index_of(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "indexOf")?;
    let needle = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let mut work = 0usize;
    for i in 0..rec.length {
        rt.work_step(&mut work)?;
        let el = read_ta_elem_mut(rt, rec, i);
        if rt.strict_eq(el, needle) {
            return Ok(JsValue::from_int32(i as i32));
        }
    }
    Ok(JsValue::from_int32(-1))
}

fn ta_includes(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "includes")?;
    let needle = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let mut work = 0usize;
    for i in 0..rec.length {
        rt.work_step(&mut work)?;
        let el = read_ta_elem_mut(rt, rec, i);
        if rt.strict_eq(el, needle)
            || (el.as_number().is_some_and(|n| n.is_nan())
                && needle.as_number().is_some_and(|n| n.is_nan()))
        {
            return Ok(JsValue::TRUE);
        }
    }
    Ok(JsValue::FALSE)
}

fn ta_join(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "join")?;
    let sep = args
        .first()
        .filter(|v| !v.is_undefined())
        .map(|&v| rt.format_value(v))
        .unwrap_or_else(|| ",".into());
    let mut parts = Vec::with_capacity(rec.length.min(4096));
    let mut work = 0usize;
    let mut est_len = 0usize;
    for i in 0..rec.length {
        rt.work_step(&mut work)?;
        let el = read_ta_elem_mut(rt, rec, i);
        let s = rt.format_value(el);
        est_len = est_len.saturating_add(s.len()).saturating_add(sep.len());
        if est_len > crate::vm::MAX_SINGLE_ALLOC_BYTES {
            return Err(VmError::RangeError("Invalid string length".into()));
        }
        parts.push(s);
        if (work & 1023) == 0 {
            rt.ensure_heap_bytes(est_len.saturating_mul(2).saturating_add(24))?;
        }
    }
    rt.ensure_heap_bytes(est_len.saturating_mul(2).saturating_add(24))?;
    Ok(rt.alloc_string_value(&parts.join(&sep)))
}

fn ta_reverse(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "reverse")?;
    let es = rec.kind.elem_size();
    let mut lo = 0usize;
    let mut hi = rec.length;
    let mut work = 0usize;
    while lo + 1 < hi {
        rt.work_step(&mut work)?;
        hi -= 1;
        let p_lo = rec.byte_offset + lo * es;
        let p_hi = rec.byte_offset + hi * es;
        let buf = rt.heap.buffers.get_mut(rec.buffer_id.0);
        for b in 0..es {
            buf.swap(p_lo + b, p_hi + b);
        }
        lo += 1;
    }
    Ok(this)
}

fn ta_to_string(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    ta_join(rt, realm, this, &[])
}

fn ta_reduce(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "reduce")?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "TypedArray.reduce callback must be a function".into(),
        ));
    }
    let root = rt.push_root(this);
    rt.push_root(cb);
    let (mut acc, start) = if let Some(&init) = args.get(1) {
        (init, 0)
    } else if rec.length > 0 {
        (read_ta_elem_mut(rt, rec, 0), 1)
    } else {
        rt.pop_roots(root);
        return Err(VmError::TypeError(
            "reduce of empty array with no initial value".into(),
        ));
    };
    let mut acc_mark = rt.push_root(acc);
    let mut work = 0usize;
    for i in start..rec.length {
        if let Err(err) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(err);
        }
        let el = read_ta_elem_mut(rt, rec, i);
        let el_mark = rt.push_root(el);
        let res = rt.call_value(
            realm,
            cb,
            JsValue::UNDEFINED,
            &[acc, el, JsValue::from_int32(i as i32), this],
        );
        rt.pop_roots(el_mark);
        match res {
            Ok(v) => {
                rt.pop_roots(acc_mark);
                acc = v;
                acc_mark = rt.push_root(acc);
            }
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        }
    }
    let _ = acc_mark;
    rt.pop_roots(root);
    Ok(acc)
}

fn ta_reduce_right(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "reduceRight")?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "TypedArray.reduceRight callback must be a function".into(),
        ));
    }
    let root = rt.push_root(this);
    rt.push_root(cb);
    let (mut acc, end) = if let Some(&init) = args.get(1) {
        (init, rec.length)
    } else if rec.length > 0 {
        (read_ta_elem_mut(rt, rec, rec.length - 1), rec.length - 1)
    } else {
        rt.pop_roots(root);
        return Err(VmError::TypeError(
            "reduceRight of empty array with no initial value".into(),
        ));
    };
    let mut acc_mark = rt.push_root(acc);
    let mut i = end;
    let mut work = 0usize;
    while i > 0 {
        if let Err(err) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(err);
        }
        i -= 1;
        let el = read_ta_elem_mut(rt, rec, i);
        let el_mark = rt.push_root(el);
        let res = rt.call_value(
            realm,
            cb,
            JsValue::UNDEFINED,
            &[acc, el, JsValue::from_int32(i as i32), this],
        );
        rt.pop_roots(el_mark);
        match res {
            Ok(v) => {
                rt.pop_roots(acc_mark);
                acc = v;
                acc_mark = rt.push_root(acc);
            }
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        }
    }
    let _ = acc_mark;
    rt.pop_roots(root);
    Ok(acc)
}

fn ta_filter(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "filter")?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "TypedArray.filter callback must be a function".into(),
        ));
    }
    let this_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let root = rt.push_root(this);
    rt.push_root(cb);
    rt.push_root(this_arg);
    let es = rec.kind.elem_size();
    let tmp_byte_len = rec
        .length
        .checked_mul(es)
        .ok_or_else(|| VmError::RangeError("Invalid typed array length".into()))?;
    let (tmp_obj, tmp_buf) = match alloc_buffer_obj(rt, realm, tmp_byte_len) {
        Ok(v) => v,
        Err(err) => {
            rt.pop_roots(root);
            return Err(err);
        }
    };
    rt.push_root(JsValue::from_object(tmp_obj));
    let tmp_rec = TypedArrayRecord {
        kind: rec.kind,
        buffer_obj: tmp_obj,
        buffer_id: tmp_buf,
        byte_offset: 0,
        length: rec.length,
        length_tracking: false,
    };
    let mut count = 0usize;
    let mut work = 0usize;
    for i in 0..rec.length {
        if let Err(err) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(err);
        }
        let el = read_ta_elem_mut(rt, rec, i);
        let el_mark = rt.push_root(el);
        let keep = match rt.call_value(
            realm,
            cb,
            this_arg,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        rt.pop_roots(el_mark);
        if rt.is_truthy(keep) {
            write_ta_elem(rt, tmp_rec, count, el);
            count += 1;
        }
    }
    let out_byte_len = count
        .checked_mul(es)
        .ok_or_else(|| VmError::RangeError("Invalid typed array length".into()))?;
    let (new_obj, new_buf) = match alloc_buffer_obj(rt, realm, out_byte_len) {
        Ok(v) => v,
        Err(err) => {
            rt.pop_roots(root);
            return Err(err);
        }
    };
    let new_obj_val = JsValue::from_object(new_obj);
    rt.push_root(new_obj_val);
    let bytes = rt.heap.buffers.get(tmp_buf.0)[..count * es].to_vec();
    rt.heap.buffers.get_mut(new_buf.0).bytes = bytes;
    let new_rec = TypedArrayRecord {
        kind: rec.kind,
        buffer_obj: new_obj,
        buffer_id: new_buf,
        byte_offset: 0,
        length: count,
        length_tracking: false,
    };
    let wrapped = wrap_ta(rt, realm, new_rec);
    rt.pop_roots(root);
    Ok(JsValue::from_object(wrapped))
}

fn compare_ta_values(rt: &Runtime, a: JsValue, b: JsValue) -> std::cmp::Ordering {
    if let (Some(ba), Some(bb)) = (a.as_bigint(), b.as_bigint()) {
        return rt
            .heap
            .bigints
            .get(ba.0)
            .cmp_bigint(rt.heap.bigints.get(bb.0));
    }
    let x = a.as_number().unwrap_or(f64::NAN);
    let y = b.as_number().unwrap_or(f64::NAN);
    if x.is_nan() && y.is_nan() {
        std::cmp::Ordering::Equal
    } else if x.is_nan() {
        std::cmp::Ordering::Greater
    } else if y.is_nan() || x < y {
        std::cmp::Ordering::Less
    } else if x > y {
        std::cmp::Ordering::Greater
    } else if x == 0.0 && y == 0.0 {
        match (x.is_sign_negative(), y.is_sign_negative()) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => std::cmp::Ordering::Equal,
        }
    } else {
        std::cmp::Ordering::Equal
    }
}

fn sort_ta_values(
    rt: &mut Runtime,
    realm: RealmId,
    vals: &mut [JsValue],
    cmp: Option<JsValue>,
    work: &mut usize,
) -> Result<(), VmError> {
    if let Some(cb) = cmp {
        for i in 1..vals.len() {
            let key = vals[i];
            let mut j = i;
            while j > 0 {
                rt.work_step(work)?;
                let ord_val = rt.call_value(realm, cb, JsValue::UNDEFINED, &[vals[j - 1], key])?;
                let ord = to_number_spec(rt, realm, ord_val)?;
                if ord > 0.0 {
                    vals[j] = vals[j - 1];
                    j -= 1;
                } else {
                    break;
                }
            }
            vals[j] = key;
        }
        return Ok(());
    }
    let mut aborted: Option<VmError> = None;
    vals.sort_by(|&a, &b| {
        if aborted.is_some() {
            return std::cmp::Ordering::Equal;
        }
        if let Err(err) = rt.work_step(work) {
            aborted = Some(err);
            return std::cmp::Ordering::Equal;
        }
        compare_ta_values(rt, a, b)
    });
    if let Some(err) = aborted {
        return Err(err);
    }
    Ok(())
}

fn ta_sort(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "sort")?;
    let cmp = args.first().copied().filter(|v| !v.is_undefined());
    if let Some(cb) = cmp {
        if !cb.is_function() {
            return Err(VmError::TypeError(
                "TypedArray.sort comparator must be a function".into(),
            ));
        }
    }
    let vals_bytes = rec
        .length
        .checked_mul(std::mem::size_of::<JsValue>())
        .ok_or_else(|| VmError::RangeError("Invalid typed array length".into()))?;
    if vals_bytes > crate::vm::MAX_SINGLE_ALLOC_BYTES {
        return Err(VmError::RangeError("Invalid typed array length".into()));
    }
    rt.ensure_heap_bytes(vals_bytes)?;
    let root = rt.push_root(this);
    let mut vals = Vec::with_capacity(rec.length);
    let mut work = 0usize;
    for i in 0..rec.length {
        if let Err(err) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(err);
        }
        let v = read_ta_elem_mut(rt, rec, i);
        rt.push_root(v);
        vals.push(v);
    }
    if let Some(cb) = cmp {
        rt.push_root(cb);
        for i in 1..vals.len() {
            let key = vals[i];
            let mut j = i;
            while j > 0 {
                if let Err(err) = rt.work_step(&mut work) {
                    rt.pop_roots(root);
                    return Err(err);
                }
                let ord = match rt.call_value(realm, cb, JsValue::UNDEFINED, &[vals[j - 1], key]) {
                    Ok(v) => v.to_number_lossy(),
                    Err(e) => {
                        rt.pop_roots(root);
                        return Err(e);
                    }
                };
                if ord > 0.0 {
                    vals[j] = vals[j - 1];
                    j -= 1;
                } else {
                    break;
                }
            }
            vals[j] = key;
        }
    } else {
        let mut aborted = false;
        vals.sort_by(|&a, &b| {
            if !aborted && rt.work_step(&mut work).is_err() {
                aborted = true;
            }
            if aborted {
                std::cmp::Ordering::Equal
            } else {
                compare_ta_values(rt, a, b)
            }
        });
        if aborted {
            rt.pop_roots(root);
            return Err(VmError::Interrupted);
        }
    }
    for (i, &v) in vals.iter().enumerate() {
        if let Err(err) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(err);
        }
        write_ta_elem(rt, rec, i, v);
    }
    rt.pop_roots(root);
    Ok(this)
}

fn ta_every(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "every")?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "TypedArray.every callback must be a function".into(),
        ));
    }
    let this_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let root = rt.push_root(this);
    rt.push_root(cb);
    rt.push_root(this_arg);
    let mut work = 0usize;
    for i in 0..rec.length {
        if let Err(err) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(err);
        }
        let el = read_ta_elem_mut(rt, rec, i);
        let el_mark = rt.push_root(el);
        let ok = match rt.call_value(
            realm,
            cb,
            this_arg,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        rt.pop_roots(el_mark);
        if !rt.is_truthy(ok) {
            rt.pop_roots(root);
            return Ok(JsValue::FALSE);
        }
    }
    rt.pop_roots(root);
    Ok(JsValue::TRUE)
}

fn ta_some(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "some")?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "TypedArray.some callback must be a function".into(),
        ));
    }
    let this_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let root = rt.push_root(this);
    rt.push_root(cb);
    rt.push_root(this_arg);
    let mut work = 0usize;
    for i in 0..rec.length {
        if let Err(err) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(err);
        }
        let el = read_ta_elem_mut(rt, rec, i);
        let el_mark = rt.push_root(el);
        let ok = match rt.call_value(
            realm,
            cb,
            this_arg,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        rt.pop_roots(el_mark);
        if rt.is_truthy(ok) {
            rt.pop_roots(root);
            return Ok(JsValue::TRUE);
        }
    }
    rt.pop_roots(root);
    Ok(JsValue::FALSE)
}

fn ta_find(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "find")?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "TypedArray.find callback must be a function".into(),
        ));
    }
    let this_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let root = rt.push_root(this);
    rt.push_root(cb);
    rt.push_root(this_arg);
    let mut work = 0usize;
    for i in 0..rec.length {
        if let Err(err) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(err);
        }
        let el = read_ta_elem_mut(rt, rec, i);
        let el_mark = rt.push_root(el);
        let found = match rt.call_value(
            realm,
            cb,
            this_arg,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        rt.pop_roots(el_mark);
        if rt.is_truthy(found) {
            rt.pop_roots(root);
            return Ok(el);
        }
    }
    rt.pop_roots(root);
    Ok(JsValue::UNDEFINED)
}

fn ta_find_index(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "findIndex")?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "TypedArray.findIndex callback must be a function".into(),
        ));
    }
    let this_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let root = rt.push_root(this);
    rt.push_root(cb);
    rt.push_root(this_arg);
    let mut work = 0usize;
    for i in 0..rec.length {
        if let Err(err) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(err);
        }
        let el = read_ta_elem_mut(rt, rec, i);
        let el_mark = rt.push_root(el);
        let found = match rt.call_value(
            realm,
            cb,
            this_arg,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        rt.pop_roots(el_mark);
        if rt.is_truthy(found) {
            rt.pop_roots(root);
            return Ok(JsValue::from_int32(i as i32));
        }
    }
    rt.pop_roots(root);
    Ok(JsValue::from_int32(-1))
}

fn ta_find_last(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "findLast")?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "TypedArray.findLast callback must be a function".into(),
        ));
    }
    let this_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let root = rt.push_root(this);
    rt.push_root(cb);
    rt.push_root(this_arg);
    let mut i = rec.length;
    let mut work = 0usize;
    while i > 0 {
        if let Err(err) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(err);
        }
        i -= 1;
        let el = read_ta_elem_mut(rt, rec, i);
        let el_mark = rt.push_root(el);
        let found = match rt.call_value(
            realm,
            cb,
            this_arg,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        rt.pop_roots(el_mark);
        if rt.is_truthy(found) {
            rt.pop_roots(root);
            return Ok(el);
        }
    }
    rt.pop_roots(root);
    Ok(JsValue::UNDEFINED)
}

fn ta_find_last_index(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "findLastIndex")?;
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "TypedArray.findLastIndex callback must be a function".into(),
        ));
    }
    let this_arg = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let root = rt.push_root(this);
    rt.push_root(cb);
    rt.push_root(this_arg);
    let mut i = rec.length;
    let mut work = 0usize;
    while i > 0 {
        if let Err(err) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(err);
        }
        i -= 1;
        let el = read_ta_elem_mut(rt, rec, i);
        let el_mark = rt.push_root(el);
        let found = match rt.call_value(
            realm,
            cb,
            this_arg,
            &[el, JsValue::from_int32(i as i32), this],
        ) {
            Ok(v) => v,
            Err(e) => {
                rt.pop_roots(root);
                return Err(e);
            }
        };
        rt.pop_roots(el_mark);
        if rt.is_truthy(found) {
            rt.pop_roots(root);
            return Ok(JsValue::from_int32(i as i32));
        }
    }
    rt.pop_roots(root);
    Ok(JsValue::from_int32(-1))
}

fn ta_last_index_of(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "lastIndexOf")?;
    let len = rec.length;
    if len == 0 {
        return Ok(JsValue::from_int32(-1));
    }
    let needle = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let from = match args.get(1) {
        None => f64::INFINITY,
        Some(v) if v.is_undefined() => f64::INFINITY,
        Some(&v) => to_integer_or_infinity(rt, realm, v)?,
    };
    if from == f64::NEG_INFINITY {
        return Ok(JsValue::from_int32(-1));
    }
    let mut k: i64 = if from == f64::INFINITY {
        len as i64 - 1
    } else if from >= 0.0 {
        (from as i64).min(len as i64 - 1)
    } else {
        let rel = len as f64 + from;
        if rel < 0.0 {
            return Ok(JsValue::from_int32(-1));
        }
        rel as i64
    };
    let root = rt.push_root(this);
    rt.push_root(needle);
    let mut work = 0usize;
    while k >= 0 {
        if let Err(err) = rt.work_step(&mut work) {
            rt.pop_roots(root);
            return Err(err);
        }
        let el = read_ta_elem_mut(rt, rec, k as usize);
        if rt.strict_eq(el, needle) {
            rt.pop_roots(root);
            return Ok(JsValue::from_int32(k as i32));
        }
        k -= 1;
    }
    rt.pop_roots(root);
    Ok(JsValue::from_int32(-1))
}

fn ta_to_reversed(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "toReversed")?;
    let es = rec.kind.elem_size();
    let byte_len = rec
        .length
        .checked_mul(es)
        .ok_or_else(|| VmError::RangeError("Invalid typed array length".into()))?;
    let root = rt.push_root(this);
    let result = (|| -> Result<JsValue, VmError> {
        let (new_obj, new_buf) = alloc_buffer_obj(rt, realm, byte_len)?;
        let new_rec = TypedArrayRecord {
            kind: rec.kind,
            buffer_obj: new_obj,
            buffer_id: new_buf,
            byte_offset: 0,
            length: rec.length,
            length_tracking: false,
        };
        let out_val = JsValue::from_object(wrap_ta(rt, realm, new_rec));
        rt.push_root(out_val);
        let mut work = 0usize;
        for i in 0..rec.length {
            rt.work_step(&mut work)?;
            let v = read_ta_elem_mut(rt, rec, rec.length - 1 - i);
            let v_root = rt.push_root(v);
            write_ta_elem(rt, new_rec, i, v);
            rt.pop_roots(v_root);
        }
        Ok(out_val)
    })();
    rt.pop_roots(root);
    result
}

fn ta_to_sorted(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "toSorted")?;
    let cmp = args.first().copied().filter(|v| !v.is_undefined());
    if let Some(cb) = cmp {
        if !rt.is_callable_value(cb) {
            return Err(VmError::TypeError(
                "TypedArray.toSorted comparator must be a function".into(),
            ));
        }
    }
    let root = rt.push_root(this);
    if let Some(cb) = cmp {
        rt.push_root(cb);
    }
    let result = (|| -> Result<JsValue, VmError> {
        let vals_bytes = rec
            .length
            .checked_mul(std::mem::size_of::<JsValue>())
            .ok_or_else(|| VmError::RangeError("Invalid typed array length".into()))?;
        if vals_bytes > crate::vm::MAX_SINGLE_ALLOC_BYTES {
            return Err(VmError::RangeError("Invalid typed array length".into()));
        }
        rt.ensure_heap_bytes(vals_bytes)?;
        let mut vals = Vec::with_capacity(rec.length);
        let mut work = 0usize;
        for i in 0..rec.length {
            rt.work_step(&mut work)?;
            let v = read_ta_elem_mut(rt, rec, i);
            rt.push_root(v);
            vals.push(v);
        }
        sort_ta_values(rt, realm, &mut vals, cmp, &mut work)?;
        let es = rec.kind.elem_size();
        let byte_len = rec
            .length
            .checked_mul(es)
            .ok_or_else(|| VmError::RangeError("Invalid typed array length".into()))?;
        let (new_obj, new_buf) = alloc_buffer_obj(rt, realm, byte_len)?;
        let new_rec = TypedArrayRecord {
            kind: rec.kind,
            buffer_obj: new_obj,
            buffer_id: new_buf,
            byte_offset: 0,
            length: rec.length,
            length_tracking: false,
        };
        let out_val = JsValue::from_object(wrap_ta(rt, realm, new_rec));
        rt.push_root(out_val);
        for (i, &v) in vals.iter().enumerate() {
            rt.work_step(&mut work)?;
            write_ta_elem(rt, new_rec, i, v);
        }
        Ok(out_val)
    })();
    rt.pop_roots(root);
    result
}

fn ta_with(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "with")?;
    let index = to_integer_or_infinity(
        rt,
        realm,
        args.first().copied().unwrap_or(JsValue::UNDEFINED),
    )?;
    let len = rec.length as f64;
    let actual = if index >= 0.0 { index } else { len + index };
    if actual < 0.0 || actual >= len {
        return Err(VmError::RangeError(
            "Invalid index for TypedArray.prototype.with".into(),
        ));
    }
    let idx = actual as usize;
    let value = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let root = rt.push_root(this);
    rt.push_root(value);
    let result = (|| -> Result<JsValue, VmError> {
        let es = rec.kind.elem_size();
        let byte_len = rec
            .length
            .checked_mul(es)
            .ok_or_else(|| VmError::RangeError("Invalid typed array length".into()))?;
        let (new_obj, new_buf) = alloc_buffer_obj(rt, realm, byte_len)?;
        let new_rec = TypedArrayRecord {
            kind: rec.kind,
            buffer_obj: new_obj,
            buffer_id: new_buf,
            byte_offset: 0,
            length: rec.length,
            length_tracking: false,
        };
        let out_val = JsValue::from_object(wrap_ta(rt, realm, new_rec));
        rt.push_root(out_val);
        let mut copied = 0usize;
        while copied < byte_len {
            rt.tick_work()?;
            let chunk = (byte_len - copied).min(1024);
            let src_start = rec.byte_offset + copied;
            let chunk_bytes =
                rt.heap.buffers.get(rec.buffer_id.0)[src_start..src_start + chunk].to_vec();
            rt.heap.buffers.get_mut(new_buf.0)[copied..copied + chunk]
                .copy_from_slice(&chunk_bytes);
            copied += chunk;
        }
        write_ta_converted(rt, realm, new_rec, idx, value)?;
        Ok(out_val)
    })();
    rt.pop_roots(root);
    result
}

fn ta_copy_within(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "copyWithin")?;
    let len = rec.length;
    let target = relative_index(
        args.first().map(|v| v.to_number_lossy()).unwrap_or(0.0),
        len,
    );
    let start = relative_index(args.get(1).map(|v| v.to_number_lossy()).unwrap_or(0.0), len);
    let end = args
        .get(2)
        .filter(|v| !v.is_undefined())
        .map(|v| relative_index(v.to_number_lossy(), len))
        .unwrap_or(len);
    let count = end.saturating_sub(start).min(len.saturating_sub(target));
    if count > 0 {
        rt.tick_work()?;
        let es = rec.kind.elem_size();
        let src = rec.byte_offset + start * es;
        let dst = rec.byte_offset + target * es;
        let nbytes = count * es;
        let buf = rt.heap.buffers.get_mut(rec.buffer_id.0);
        buf.copy_within(src..src + nbytes, dst);
    }
    Ok(this)
}

fn ta_at(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let rec = require_ta(rt, this, "at")?;
    let raw = args.first().map(|v| v.to_number_lossy()).unwrap_or(0.0);
    let idx = if raw.is_nan() { 0.0 } else { raw.trunc() };
    let len = rec.length as f64;
    let rel = if idx < 0.0 { len + idx } else { idx };
    if rel < 0.0 || rel >= len {
        return Ok(JsValue::UNDEFINED);
    }
    Ok(read_ta_elem_mut(rt, rec, rel as usize))
}

#[derive(Clone, Copy)]
enum TaIterKind {
    Keys,
    Values,
    Entries,
}

impl TaIterKind {
    fn code(self) -> i32 {
        match self {
            Self::Keys => 0,
            Self::Values => 1,
            Self::Entries => 2,
        }
    }
    fn from_code(code: i32) -> Self {
        match code {
            0 => Self::Keys,
            2 => Self::Entries,
            _ => Self::Values,
        }
    }
}

fn make_ta_iterator(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    kind: TaIterKind,
) -> Result<JsValue, VmError> {
    let _ = require_ta(rt, this, "iterator")?;
    let proto = rt.realms[realm.0 as usize].object_proto;
    let root = rt.push_root(this);
    let iter_obj = rt.heap.alloc_object(Some(proto));
    let target_atom = rt.atoms.intern("__iter_target");
    let idx_atom = rt.atoms.intern("__idx");
    let kind_atom = rt.atoms.intern("__iter_kind");
    rt.heap.set_own_property(iter_obj, target_atom, this);
    rt.heap
        .set_own_property(iter_obj, idx_atom, JsValue::from_int32(0));
    rt.heap
        .set_own_property(iter_obj, kind_atom, JsValue::from_int32(kind.code()));
    define_method(rt, iter_obj, "next", ta_iter_next);
    let self_fn = rt.heap.register_native_fn(AtomId::ITERATOR, ta_iter_self);
    rt.heap.set_own_property_with_flags(
        iter_obj,
        crate::arena::SymbolId::ITERATOR.into(),
        JsValue::from_native_fn(self_fn),
        PropertyFlags::BUILTIN_METHOD,
    );
    rt.pop_roots(root);
    Ok(JsValue::from_object(iter_obj))
}

fn ta_iter_self(
    _rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(this)
}

fn ta_iterator(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    make_ta_iterator(rt, realm, this, TaIterKind::Values)
}

fn ta_keys(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    make_ta_iterator(rt, realm, this, TaIterKind::Keys)
}

fn ta_values(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    make_ta_iterator(rt, realm, this, TaIterKind::Values)
}

fn ta_entries(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    make_ta_iterator(rt, realm, this, TaIterKind::Entries)
}

fn ta_iter_next(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(iter_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "iterator.next called on non-object".into(),
        ));
    };
    let target_atom = rt.atoms.intern("__iter_target");
    let idx_atom = rt.atoms.intern("__idx");
    let kind_atom = rt.atoms.intern("__iter_kind");
    let ta_val = rt.heap.get_property(iter_id, target_atom);
    let idx = rt
        .heap
        .get_property(iter_id, idx_atom)
        .as_int32()
        .unwrap_or(0)
        .max(0) as usize;
    let kind = TaIterKind::from_code(
        rt.heap
            .get_property(iter_id, kind_atom)
            .as_int32()
            .unwrap_or(1),
    );
    let root = rt.push_root(ta_val);
    let proto = rt.realms[realm.0 as usize].object_proto;
    let rec = ta_val
        .as_object()
        .and_then(|ta_obj| get_typed_array(rt, ta_obj));
    let Some(rec) = rec else {
        let res = rt.heap.alloc_object(Some(proto));
        rt.heap
            .set_own_property(res, AtomId::VALUE, JsValue::UNDEFINED);
        rt.heap.set_own_property(res, AtomId::DONE, JsValue::TRUE);
        rt.pop_roots(root);
        return Ok(JsValue::from_object(res));
    };
    if idx >= ta_effective_length(rt, &rec) {
        let res = rt.heap.alloc_object(Some(proto));
        rt.heap
            .set_own_property(res, AtomId::VALUE, JsValue::UNDEFINED);
        rt.heap.set_own_property(res, AtomId::DONE, JsValue::TRUE);
        rt.pop_roots(root);
        return Ok(JsValue::from_object(res));
    }
    let value_val = match kind {
        TaIterKind::Keys => JsValue::from_int32(idx as i32),
        TaIterKind::Values | TaIterKind::Entries => read_ta_elem_mut(rt, rec, idx),
    };
    rt.push_root(value_val);
    let step_val = match kind {
        TaIterKind::Keys | TaIterKind::Values => value_val,
        TaIterKind::Entries => {
            let arr = rt
                .heap
                .alloc_array(vec![JsValue::from_int32(idx as i32), value_val]);
            JsValue::from_array(arr)
        }
    };
    rt.push_root(step_val);
    rt.heap
        .set_own_property(iter_id, idx_atom, JsValue::from_int32((idx + 1) as i32));
    let res = rt.heap.alloc_object(Some(proto));
    rt.heap.set_own_property(res, AtomId::VALUE, step_val);
    rt.heap.set_own_property(res, AtomId::DONE, JsValue::FALSE);
    rt.pop_roots(root);
    Ok(JsValue::from_object(res))
}

// --- DataView ---

fn dv_buffer_getter(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "DataView.prototype.buffer called on non-DataView".into(),
        ));
    };
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex != ObjectRecord::NO_EXOTIC {
        if let ExoticData::DataView { buffer_obj, .. } = rt.heap.exotics.get(ex) {
            return Ok(JsValue::from_object(*buffer_obj));
        }
    }
    Err(VmError::TypeError(
        "DataView.prototype.buffer called on non-DataView".into(),
    ))
}

fn dv_is_detached(rt: &Runtime, this: JsValue) -> bool {
    let Some(obj_id) = this.as_object() else {
        return false;
    };
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex == ObjectRecord::NO_EXOTIC {
        return false;
    }
    if let ExoticData::DataView { buffer_id, .. } = rt.heap.exotics.get(ex) {
        rt.heap.buffers.get(buffer_id.0).detached
    } else {
        false
    }
}

fn dv_byte_length_getter(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    if dv_is_detached(rt, this) {
        return Ok(JsValue::from_number(0.0));
    }
    let info = dv_info(rt, this, "byteLength")?;
    Ok(JsValue::from_number(info.byte_length as f64))
}

fn dv_byte_offset_getter(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    if dv_is_detached(rt, this) {
        return Ok(JsValue::from_number(0.0));
    }
    let info = dv_info(rt, this, "byteOffset")?;
    Ok(JsValue::from_number(info.byte_offset as f64))
}

struct DvInfo {
    buffer_id: BufferId,
    byte_offset: usize,
    byte_length: usize,
}

fn dv_info(rt: &Runtime, this: JsValue, name: &str) -> Result<DvInfo, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(format!(
            "DataView.prototype.{name} called on non-DataView"
        )));
    };
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    let (buffer_obj, buffer_id, byte_offset, byte_length, auto_length) =
        if ex != ObjectRecord::NO_EXOTIC {
            match *rt.heap.exotics.get(ex) {
                ExoticData::DataView {
                    buffer_obj,
                    buffer_id,
                    byte_offset,
                    byte_length,
                    auto_length,
                } => (buffer_obj, buffer_id, byte_offset, byte_length, auto_length),
                _ => {
                    return Err(VmError::TypeError(format!(
                        "DataView.prototype.{name} called on non-DataView"
                    )))
                }
            }
        } else {
            return Err(VmError::TypeError(format!(
                "DataView.prototype.{name} called on non-DataView"
            )));
        };
    let buf = rt.heap.buffers.get(buffer_id.0);
    if buf.detached {
        return Err(VmError::TypeError(
            "DataView is detached from its ArrayBuffer".into(),
        ));
    }
    let blen = buf.bytes.len();
    let byte_length = if auto_length {
        if byte_offset > blen {
            return Err(VmError::TypeError("DataView is out of bounds".into()));
        }
        blen - byte_offset
    } else {
        match byte_offset.checked_add(byte_length) {
            Some(end) if end <= blen => byte_length,
            _ => return Err(VmError::TypeError("DataView is out of bounds".into())),
        }
    };
    let _ = buffer_obj;
    Ok(DvInfo {
        buffer_id,
        byte_offset,
        byte_length,
    })
}

fn ctor_data_view(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(buf_obj) = args.first().copied().and_then(|v| v.as_object()) else {
        return Err(VmError::TypeError(
            "First argument to DataView must be an ArrayBuffer".into(),
        ));
    };
    let ex = rt.heap.objects.get(buf_obj.0).exotic;
    let buffer_id = if ex != ObjectRecord::NO_EXOTIC {
        match *rt.heap.exotics.get(ex) {
            ExoticData::ArrayBuffer(b) | ExoticData::SharedArrayBuffer(b) => b,
            _ => {
                return Err(VmError::TypeError(
                    "First argument to DataView must be an ArrayBuffer".into(),
                ))
            }
        }
    } else {
        return Err(VmError::TypeError(
            "First argument to DataView must be an ArrayBuffer".into(),
        ));
    };
    let (total, detached, resizable) = {
        let buf = rt.heap.buffers.get(buffer_id.0);
        (buf.bytes.len(), buf.detached, buf.max_byte_len.is_some())
    };
    if detached {
        return Err(VmError::TypeError(
            "Cannot perform DataView constructor on a detached ArrayBuffer".into(),
        ));
    }
    let byte_offset = match args.get(1) {
        Some(v) if !v.is_undefined() => {
            to_index_value(*v, "Start offset is outside the bounds of the buffer")?
        }
        _ => 0,
    };
    if byte_offset > total {
        return Err(VmError::RangeError(
            "Start offset is outside the bounds of the buffer".into(),
        ));
    }
    let (byte_length, auto_length) = match args.get(2) {
        Some(v) if !v.is_undefined() => {
            let len = to_index_value(*v, "Invalid DataView length")?;
            if len > total - byte_offset {
                return Err(VmError::RangeError("Invalid DataView length".into()));
            }
            (len, false)
        }
        _ => (total - byte_offset, resizable),
    };
    let proto = rt.realms[realm.0 as usize].data_view_proto;
    let obj = rt.heap.alloc_object_with_exotic(
        Some(proto),
        ExoticData::DataView {
            buffer_obj: buf_obj,
            buffer_id,
            byte_offset,
            byte_length,
            auto_length,
        },
    );
    Ok(JsValue::from_object(obj))
}

fn dv_view(
    rt: &Runtime,
    this: JsValue,
    offset_arg: Option<&JsValue>,
    width: usize,
) -> Result<(BufferId, usize), VmError> {
    let info = dv_info(rt, this, "method")?;
    let rel_f = offset_arg.map(|v| v.to_number_lossy()).unwrap_or(0.0);
    if !rel_f.is_finite() || rel_f < 0.0 {
        return Err(VmError::RangeError(
            "Offset is outside the bounds of the DataView".into(),
        ));
    }
    let rel = rel_f as usize;
    if rel > info.byte_length || width > info.byte_length - rel {
        return Err(VmError::RangeError(
            "Offset is outside the bounds of the DataView".into(),
        ));
    }
    Ok((info.buffer_id, info.byte_offset + rel))
}

fn dv_get_i8(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 1)?;
    Ok(JsValue::from_int32(
        rt.heap.buffers.get(b.0)[p] as i8 as i32,
    ))
}
fn dv_set_i8(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 1)?;
    let v = args.get(1).map(|x| x.to_number_lossy()).unwrap_or(0.0) as i64 as i8 as u8;
    rt.heap.buffers.get_mut(b.0)[p] = v;
    Ok(JsValue::UNDEFINED)
}
fn dv_get_u8(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 1)?;
    Ok(JsValue::from_int32(rt.heap.buffers.get(b.0)[p] as i32))
}
fn dv_set_u8(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 1)?;
    let v = args.get(1).map(|x| x.to_number_lossy()).unwrap_or(0.0) as i64 as u8;
    rt.heap.buffers.get_mut(b.0)[p] = v;
    Ok(JsValue::UNDEFINED)
}
fn dv_get_i16(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 2)?;
    let le = args.get(1).is_some_and(|v| rt.is_truthy(*v));
    let buf = rt.heap.buffers.get(b.0);
    let arr = [buf[p], buf[p + 1]];
    let v = if le {
        i16::from_le_bytes(arr)
    } else {
        i16::from_be_bytes(arr)
    };
    Ok(JsValue::from_int32(v as i32))
}
fn dv_set_i16(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 2)?;
    let v = args.get(1).map(|x| x.to_number_lossy()).unwrap_or(0.0) as i64 as i16;
    let le = args.get(2).is_some_and(|x| rt.is_truthy(*x));
    let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
    rt.heap.buffers.get_mut(b.0)[p..p + 2].copy_from_slice(&bytes);
    Ok(JsValue::UNDEFINED)
}
fn dv_get_u16(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 2)?;
    let le = args.get(1).is_some_and(|v| rt.is_truthy(*v));
    let buf = rt.heap.buffers.get(b.0);
    let arr = [buf[p], buf[p + 1]];
    let v = if le {
        u16::from_le_bytes(arr)
    } else {
        u16::from_be_bytes(arr)
    };
    Ok(JsValue::from_int32(v as i32))
}
fn dv_set_u16(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 2)?;
    let v = args.get(1).map(|x| x.to_number_lossy()).unwrap_or(0.0) as i64 as u16;
    let le = args.get(2).is_some_and(|x| rt.is_truthy(*x));
    let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
    rt.heap.buffers.get_mut(b.0)[p..p + 2].copy_from_slice(&bytes);
    Ok(JsValue::UNDEFINED)
}
fn dv_get_i32(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 4)?;
    let le = args.get(1).is_some_and(|v| rt.is_truthy(*v));
    let buf = rt.heap.buffers.get(b.0);
    let arr = [buf[p], buf[p + 1], buf[p + 2], buf[p + 3]];
    let v = if le {
        i32::from_le_bytes(arr)
    } else {
        i32::from_be_bytes(arr)
    };
    Ok(JsValue::from_int32(v))
}
fn dv_set_i32(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 4)?;
    let v = args.get(1).map(|x| x.to_number_lossy()).unwrap_or(0.0) as i64 as i32;
    let le = args.get(2).is_some_and(|x| rt.is_truthy(*x));
    let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
    rt.heap.buffers.get_mut(b.0)[p..p + 4].copy_from_slice(&bytes);
    Ok(JsValue::UNDEFINED)
}
fn dv_get_u32(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 4)?;
    let le = args.get(1).is_some_and(|v| rt.is_truthy(*v));
    let buf = rt.heap.buffers.get(b.0);
    let arr = [buf[p], buf[p + 1], buf[p + 2], buf[p + 3]];
    let v = if le {
        u32::from_le_bytes(arr)
    } else {
        u32::from_be_bytes(arr)
    };
    Ok(JsValue::from_number(v as f64))
}
fn dv_set_u32(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 4)?;
    let v = args.get(1).map(|x| x.to_number_lossy()).unwrap_or(0.0) as i64 as u32;
    let le = args.get(2).is_some_and(|x| rt.is_truthy(*x));
    let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
    rt.heap.buffers.get_mut(b.0)[p..p + 4].copy_from_slice(&bytes);
    Ok(JsValue::UNDEFINED)
}
fn dv_get_f32(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 4)?;
    let le = args.get(1).is_some_and(|v| rt.is_truthy(*v));
    let buf = rt.heap.buffers.get(b.0);
    let arr = [buf[p], buf[p + 1], buf[p + 2], buf[p + 3]];
    let v = if le {
        f32::from_le_bytes(arr)
    } else {
        f32::from_be_bytes(arr)
    };
    Ok(JsValue::from_number(v as f64))
}
fn dv_set_f32(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 4)?;
    let v = args.get(1).map(|x| x.to_number_lossy()).unwrap_or(f64::NAN) as f32;
    let le = args.get(2).is_some_and(|x| rt.is_truthy(*x));
    let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
    rt.heap.buffers.get_mut(b.0)[p..p + 4].copy_from_slice(&bytes);
    Ok(JsValue::UNDEFINED)
}
fn dv_get_f64(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 8)?;
    let le = args.get(1).is_some_and(|v| rt.is_truthy(*v));
    let buf = rt.heap.buffers.get(b.0);
    let arr = [
        buf[p],
        buf[p + 1],
        buf[p + 2],
        buf[p + 3],
        buf[p + 4],
        buf[p + 5],
        buf[p + 6],
        buf[p + 7],
    ];
    let v = if le {
        f64::from_le_bytes(arr)
    } else {
        f64::from_be_bytes(arr)
    };
    Ok(JsValue::from_number(v))
}
fn dv_set_f64(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 8)?;
    let v = args.get(1).map(|x| x.to_number_lossy()).unwrap_or(f64::NAN);
    let le = args.get(2).is_some_and(|x| rt.is_truthy(*x));
    let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
    rt.heap.buffers.get_mut(b.0)[p..p + 8].copy_from_slice(&bytes);
    Ok(JsValue::UNDEFINED)
}
fn dv_get_bi64(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 8)?;
    let le = args.get(1).is_some_and(|v| rt.is_truthy(*v));
    let buf = rt.heap.buffers.get(b.0);
    let arr = [
        buf[p],
        buf[p + 1],
        buf[p + 2],
        buf[p + 3],
        buf[p + 4],
        buf[p + 5],
        buf[p + 6],
        buf[p + 7],
    ];
    let v = if le {
        i64::from_le_bytes(arr)
    } else {
        i64::from_be_bytes(arr)
    };
    Ok(rt.alloc_bigint_value(JsBigInt::from_i64(v)))
}
fn dv_set_bi64(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 8)?;
    let v = match args.get(1).copied().and_then(|x| x.as_bigint()) {
        Some(bi) => rt.heap.bigints.get(bi.0).to_i64_wrapping(),
        None => {
            return Err(VmError::TypeError(
                "DataView.setBigInt64 requires a BigInt".into(),
            ))
        }
    };
    let le = args.get(2).is_some_and(|x| rt.is_truthy(*x));
    let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
    rt.heap.buffers.get_mut(b.0)[p..p + 8].copy_from_slice(&bytes);
    Ok(JsValue::UNDEFINED)
}
fn dv_get_bu64(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 8)?;
    let le = args.get(1).is_some_and(|v| rt.is_truthy(*v));
    let buf = rt.heap.buffers.get(b.0);
    let arr = [
        buf[p],
        buf[p + 1],
        buf[p + 2],
        buf[p + 3],
        buf[p + 4],
        buf[p + 5],
        buf[p + 6],
        buf[p + 7],
    ];
    let v = if le {
        u64::from_le_bytes(arr)
    } else {
        u64::from_be_bytes(arr)
    };
    Ok(rt.alloc_bigint_value(JsBigInt::from_u64(v)))
}
fn dv_set_bu64(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (b, p) = dv_view(rt, this, args.first(), 8)?;
    let v = match args.get(1).copied().and_then(|x| x.as_bigint()) {
        Some(bi) => rt.heap.bigints.get(bi.0).to_u64_wrapping(),
        None => {
            return Err(VmError::TypeError(
                "DataView.setBigUint64 requires a BigInt".into(),
            ))
        }
    };
    let le = args.get(2).is_some_and(|x| rt.is_truthy(*x));
    let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
    rt.heap.buffers.get_mut(b.0)[p..p + 8].copy_from_slice(&bytes);
    Ok(JsValue::UNDEFINED)
}
