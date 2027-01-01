use js_common::AtomId;

use crate::arena::{ObjectId, RealmId, SymbolId};
use crate::builtins::define_method;
use crate::embedder::VmError;
use crate::heap::{ExoticData, GeneratorStatus, ObjectRecord};
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

pub enum ResumeMode {
    Next(JsValue),
    Return(JsValue),
    Throw(JsValue),
}

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let gen_proto = rt.realms[realm.0 as usize].generator_proto;
    define_method(rt, gen_proto, "next", gen_next);
    define_method(rt, gen_proto, "return", gen_return);
    define_method(rt, gen_proto, "throw", gen_throw);

    let iter_atom = AtomId::ITERATOR;
    let iter_fn = rt.heap.register_native_fn(iter_atom, gen_self_iterator);
    rt.heap.set_own_property_with_flags(
        gen_proto,
        SymbolId::ITERATOR.into(),
        JsValue::from_native_fn(iter_fn),
        PropertyFlags::BUILTIN_METHOD,
    );
}

fn gen_self_iterator(
    _rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(this)
}

fn require_generator(this: JsValue, rt: &Runtime) -> Result<ObjectId, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "Method called on incompatible receiver".into(),
        ));
    };
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex != ObjectRecord::NO_EXOTIC && matches!(rt.heap.exotics.get(ex), ExoticData::Generator(_))
    {
        Ok(obj_id)
    } else {
        Err(VmError::TypeError(
            "Method called on non-Generator object".into(),
        ))
    }
}

pub fn make_iter_result(rt: &mut Runtime, realm: RealmId, value: JsValue, done: bool) -> JsValue {
    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    let res = rt.heap.alloc_object(Some(obj_proto));
    rt.heap.set_own_property(res, AtomId::VALUE, value);
    rt.heap
        .set_own_property(res, AtomId::DONE, JsValue::from_bool(done));
    JsValue::from_object(res)
}

fn gen_next(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let gen_id = require_generator(this, rt)?;
    let arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    rt.resume_generator(realm, gen_id, ResumeMode::Next(arg))
}

fn gen_return(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let gen_id = require_generator(this, rt)?;
    let arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    rt.resume_generator(realm, gen_id, ResumeMode::Return(arg))
}

fn gen_throw(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let gen_id = require_generator(this, rt)?;
    let arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    rt.resume_generator(realm, gen_id, ResumeMode::Throw(arg))
}

pub fn set_generator_completed(rt: &mut Runtime, gen_id: ObjectId) {
    let ex = rt.heap.objects.get(gen_id.0).exotic;
    if ex != ObjectRecord::NO_EXOTIC {
        if let ExoticData::Generator(gen) = rt.heap.exotics.get_mut(ex) {
            gen.status = GeneratorStatus::Completed;
            gen.regs.clear();
            gen.upvalues.clear();
            gen.raw_args.clear();
        }
    }
}
