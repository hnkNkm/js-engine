use js_common::AtomId;

use crate::arena::{BufferId, ObjectId, RealmId};
use crate::builtins::define_method;
use crate::embedder::VmError;
use crate::heap::{ExoticData, ObjectRecord};
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypedArrayKind {
    Uint8,
    Int32,
    Float64,
}

impl TypedArrayKind {
    #[inline]
    pub fn elem_size(self) -> usize {
        match self {
            Self::Uint8 => 1,
            Self::Int32 => 4,
            Self::Float64 => 8,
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
}

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let (obj_proto, buf_proto, ta_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (r.object_proto, r.array_buffer_proto, r.typed_array_proto)
    };

    // ArrayBuffer
    define_method(rt, buf_proto, "slice", buf_slice);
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
    rt.set_global(realm, AtomId::ARRAY_BUFFER, buf_ctor_val);

    // Shared TypedArray prototype methods
    define_method(rt, ta_proto, "set", ta_set);
    define_method(rt, ta_proto, "subarray", ta_subarray);
    let ta_iter_fn = rt.heap.register_native_fn(AtomId::ITERATOR, ta_iterator);
    rt.heap.set_own_property_with_flags(
        ta_proto,
        crate::arena::SymbolId::ITERATOR.into(),
        JsValue::from_native_fn(ta_iter_fn),
        PropertyFlags::BUILTIN_METHOD,
    );

    install_ta_ctor(rt, realm, obj_proto, ta_proto, "Uint8Array", ctor_uint8);
    install_ta_ctor(rt, realm, obj_proto, ta_proto, "Int32Array", ctor_int32);
    install_ta_ctor(rt, realm, obj_proto, ta_proto, "Float64Array", ctor_float64);
}

fn install_ta_ctor(
    rt: &mut Runtime,
    realm: RealmId,
    obj_proto: ObjectId,
    ta_proto: ObjectId,
    name: &str,
    ctor: crate::heap::NativeFn,
) {
    let atom = rt.atoms.intern(name);
    let ctor_id = rt.heap.register_native_ctor(atom, ctor);
    let ctor_val = JsValue::from_native_fn(ctor_id);
    let backing = rt.heap.ensure_native_backing_object(ctor_id, obj_proto);
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(ta_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.set_global(realm, atom, ctor_val);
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

pub fn read_ta_elem(rt: &Runtime, rec: TypedArrayRecord, idx: usize) -> JsValue {
    if idx >= rec.length {
        return JsValue::UNDEFINED;
    }
    let buf = rt.heap.buffers.get(rec.buffer_id.0);
    let pos = rec.byte_offset + idx * rec.kind.elem_size();
    match rec.kind {
        TypedArrayKind::Uint8 => JsValue::from_int32(buf[pos] as i32),
        TypedArrayKind::Int32 => {
            let bytes = [buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]];
            JsValue::from_int32(i32::from_le_bytes(bytes))
        }
        TypedArrayKind::Float64 => {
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
            JsValue::from_number(f64::from_le_bytes(bytes))
        }
    }
}

pub fn write_ta_elem(rt: &mut Runtime, rec: TypedArrayRecord, idx: usize, val: JsValue) {
    if idx >= rec.length {
        return;
    }
    let n = val.to_number_lossy();
    let buf = rt.heap.buffers.get_mut(rec.buffer_id.0);
    let pos = rec.byte_offset + idx * rec.kind.elem_size();
    match rec.kind {
        TypedArrayKind::Uint8 => {
            buf[pos] = n as i64 as u8;
        }
        TypedArrayKind::Int32 => {
            let bytes = (n as i64 as i32).to_le_bytes();
            buf[pos..pos + 4].copy_from_slice(&bytes);
        }
        TypedArrayKind::Float64 => {
            let bytes = n.to_le_bytes();
            buf[pos..pos + 8].copy_from_slice(&bytes);
        }
    }
}

fn alloc_buffer_obj(rt: &mut Runtime, realm: RealmId, byte_len: usize) -> (ObjectId, BufferId) {
    let buf_id = rt.heap.alloc_buffer(vec![0u8; byte_len]);
    let proto = rt.realms[realm.0 as usize].array_buffer_proto;
    let obj = rt
        .heap
        .alloc_object_with_exotic(Some(proto), ExoticData::ArrayBuffer(buf_id));
    rt.heap.set_own_property_with_flags(
        obj,
        AtomId::BYTE_LENGTH.into(),
        JsValue::from_int32(byte_len as i32),
        PropertyFlags::NON_ENUM_CONST,
    );
    (obj, buf_id)
}

fn ctor_array_buffer(
    rt: &mut Runtime,
    realm: RealmId,
    _t: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let len = args.first().map(|v| v.to_number_lossy()).unwrap_or(0.0);
    if !len.is_finite() || len < 0.0 {
        return Err(VmError::RangeError("invalid ArrayBuffer length".into()));
    }
    let (obj, _) = alloc_buffer_obj(rt, realm, len as usize);
    Ok(JsValue::from_object(obj))
}

fn buf_slice(rt: &mut Runtime, realm: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError("ArrayBuffer.prototype.slice on non-buffer".into()));
    };
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    let buf_id = if ex != ObjectRecord::NO_EXOTIC {
        match rt.heap.exotics.get(ex) {
            ExoticData::ArrayBuffer(b) => *b,
            _ => return Err(VmError::TypeError("not an ArrayBuffer".into())),
        }
    } else {
        return Err(VmError::TypeError("not an ArrayBuffer".into()));
    };
    let src = rt.heap.buffers.get(buf_id.0).clone();
    let len = src.len();
    let start = args
        .first()
        .map(|v| (v.to_number_lossy().max(0.0) as usize).min(len))
        .unwrap_or(0);
    let end = args
        .get(1)
        .filter(|v| !v.is_undefined())
        .map(|v| (v.to_number_lossy().max(0.0) as usize).min(len))
        .unwrap_or(len);
    let slice = if start < end {
        src[start..end].to_vec()
    } else {
        Vec::new()
    };
    let (new_obj, new_buf) = alloc_buffer_obj(rt, realm, slice.len());
    *rt.heap.buffers.get_mut(new_buf.0) = slice;
    Ok(JsValue::from_object(new_obj))
}

fn make_ta(
    rt: &mut Runtime,
    realm: RealmId,
    kind: TypedArrayKind,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let first = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let (buffer_obj, buffer_id, byte_offset, length) = if let Some(obj_id) = first.as_object() {
        let ex = rt.heap.objects.get(obj_id.0).exotic;
        if ex != ObjectRecord::NO_EXOTIC {
            if let ExoticData::ArrayBuffer(bid) = *rt.heap.exotics.get(ex) {
                let total_bytes = rt.heap.buffers.get(bid.0).len();
                let off = args
                    .get(1)
                    .map(|v| v.to_number_lossy().max(0.0) as usize)
                    .unwrap_or(0);
                let len = args
                    .get(2)
                    .filter(|v| !v.is_undefined())
                    .map(|v| v.to_number_lossy().max(0.0) as usize)
                    .unwrap_or_else(|| total_bytes.saturating_sub(off) / kind.elem_size());
                (obj_id, bid, off, len)
            } else {
                let (o, b) = alloc_buffer_obj(rt, realm, 0);
                (o, b, 0, 0)
            }
        } else {
            let (o, b) = alloc_buffer_obj(rt, realm, 0);
            (o, b, 0, 0)
        }
    } else if let Some(arr_id) = first.as_array() {
        let els = rt.heap.arrays.get(arr_id.0).elements.clone();
        let (o, b) = alloc_buffer_obj(rt, realm, els.len() * kind.elem_size());
        let rec = TypedArrayRecord {
            kind,
            buffer_obj: o,
            buffer_id: b,
            byte_offset: 0,
            length: els.len(),
        };
        for (i, el) in els.into_iter().enumerate() {
            write_ta_elem(rt, rec, i, el);
        }
        (o, b, 0, rec.length)
    } else {
        let n = first.to_number_lossy().max(0.0) as usize;
        let (o, b) = alloc_buffer_obj(rt, realm, n * kind.elem_size());
        (o, b, 0, n)
    };

    let rec = TypedArrayRecord {
        kind,
        buffer_obj,
        buffer_id,
        byte_offset,
        length,
    };
    let proto = rt.realms[realm.0 as usize].typed_array_proto;
    let obj = rt
        .heap
        .alloc_object_with_exotic(Some(proto), ExoticData::TypedArray(rec));
    rt.heap.set_own_property_with_flags(
        obj,
        AtomId::LENGTH.into(),
        JsValue::from_int32(length as i32),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        obj,
        AtomId::BYTE_LENGTH.into(),
        JsValue::from_int32((length * kind.elem_size()) as i32),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        obj,
        AtomId::BYTE_OFFSET.into(),
        JsValue::from_int32(byte_offset as i32),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        obj,
        AtomId::BUFFER.into(),
        JsValue::from_object(buffer_obj),
        PropertyFlags::NON_ENUM_CONST,
    );
    Ok(JsValue::from_object(obj))
}

fn ctor_uint8(rt: &mut Runtime, realm: RealmId, _t: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    make_ta(rt, realm, TypedArrayKind::Uint8, args)
}

fn ctor_int32(rt: &mut Runtime, realm: RealmId, _t: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    make_ta(rt, realm, TypedArrayKind::Int32, args)
}

fn ctor_float64(rt: &mut Runtime, realm: RealmId, _t: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    make_ta(rt, realm, TypedArrayKind::Float64, args)
}

fn ta_set(rt: &mut Runtime, _r: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError("TypedArray.set on non-TypedArray".into()));
    };
    let Some(rec) = get_typed_array(rt, obj_id) else {
        return Err(VmError::TypeError("TypedArray.set on non-TypedArray".into()));
    };
    let offset = args
        .get(1)
        .map(|v| v.to_number_lossy().max(0.0) as usize)
        .unwrap_or(0);
    if let Some(arr_id) = args.first().copied().and_then(|v| v.as_array()) {
        let els = rt.heap.arrays.get(arr_id.0).elements.clone();
        for (i, el) in els.into_iter().enumerate() {
            write_ta_elem(rt, rec, offset + i, el);
        }
    }
    Ok(JsValue::UNDEFINED)
}

fn ta_subarray(rt: &mut Runtime, realm: RealmId, this: JsValue, args: &[JsValue]) -> Result<JsValue, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError("TypedArray.subarray on non-TypedArray".into()));
    };
    let Some(rec) = get_typed_array(rt, obj_id) else {
        return Err(VmError::TypeError("TypedArray.subarray on non-TypedArray".into()));
    };
    let start = args
        .first()
        .map(|v| (v.to_number_lossy().max(0.0) as usize).min(rec.length))
        .unwrap_or(0);
    let end = args
        .get(1)
        .filter(|v| !v.is_undefined())
        .map(|v| (v.to_number_lossy().max(0.0) as usize).min(rec.length))
        .unwrap_or(rec.length);
    let new_len = end.saturating_sub(start);
    let new_off = rec.byte_offset + start * rec.kind.elem_size();
    let new_rec = TypedArrayRecord {
        kind: rec.kind,
        buffer_obj: rec.buffer_obj,
        buffer_id: rec.buffer_id,
        byte_offset: new_off,
        length: new_len,
    };
    let proto = rt.realms[realm.0 as usize].typed_array_proto;
    let obj = rt
        .heap
        .alloc_object_with_exotic(Some(proto), ExoticData::TypedArray(new_rec));
    rt.heap.set_own_property_with_flags(
        obj,
        AtomId::LENGTH.into(),
        JsValue::from_int32(new_len as i32),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        obj,
        AtomId::BYTE_LENGTH.into(),
        JsValue::from_int32((new_len * rec.kind.elem_size()) as i32),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        obj,
        AtomId::BYTE_OFFSET.into(),
        JsValue::from_int32(new_off as i32),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        obj,
        AtomId::BUFFER.into(),
        JsValue::from_object(rec.buffer_obj),
        PropertyFlags::NON_ENUM_CONST,
    );
    Ok(JsValue::from_object(obj))
}

fn ta_iterator(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError("TypedArray iterator called on non-object".into()));
    };
    if get_typed_array(rt, obj_id).is_none() {
        return Err(VmError::TypeError("TypedArray iterator called on non-TypedArray".into()));
    }
    let proto = rt.realms[realm.0 as usize].object_proto;
    let iter_obj = rt.heap.alloc_object(Some(proto));
    rt.heap.set_own_property(iter_obj, AtomId::VALUE, this);
    let idx_atom = rt.atoms.intern("__idx");
    rt.heap
        .set_own_property(iter_obj, idx_atom, JsValue::from_int32(0));
    define_method(rt, iter_obj, "next", ta_iter_next);
    Ok(JsValue::from_object(iter_obj))
}

fn ta_iter_next(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(iter_id) = this.as_object() else {
        return Err(VmError::TypeError("iterator.next called on non-object".into()));
    };
    let ta_val = rt.heap.get_property(iter_id, AtomId::VALUE);
    let idx_atom = rt.atoms.intern("__idx");
    let idx = rt.heap.get_property(iter_id, idx_atom).as_int32().unwrap_or(0) as usize;
    let proto = rt.realms[realm.0 as usize].object_proto;
    let res = rt.heap.alloc_object(Some(proto));
    if let Some(ta_obj) = ta_val.as_object() {
        if let Some(rec) = get_typed_array(rt, ta_obj) {
            if idx < rec.length {
                let v = read_ta_elem(rt, rec, idx);
                rt.heap
                    .set_own_property(iter_id, idx_atom, JsValue::from_int32((idx + 1) as i32));
                rt.heap.set_own_property(res, AtomId::VALUE, v);
                rt.heap.set_own_property(res, AtomId::DONE, JsValue::FALSE);
                return Ok(JsValue::from_object(res));
            }
        }
    }
    rt.heap.set_own_property(res, AtomId::VALUE, JsValue::UNDEFINED);
    rt.heap.set_own_property(res, AtomId::DONE, JsValue::TRUE);
    Ok(JsValue::from_object(res))
}
