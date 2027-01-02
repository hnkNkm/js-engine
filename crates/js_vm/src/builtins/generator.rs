use js_common::AtomId;

use crate::arena::{ObjectId, RealmId, SymbolId};
use crate::builtins::define_method;
use crate::builtins::promise::{
    alloc_promise, attach_reaction, promise_resolve_value, reject_promise, resolve_promise,
    PromiseReaction,
};
use crate::embedder::VmError;
use crate::heap::{ExoticData, GeneratorStatus, NativeKind, ObjectRecord};
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

#[derive(Clone, Copy, Debug)]
pub enum ResumeMode {
    Next(JsValue),
    Return(JsValue),
    Throw(JsValue),
}

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let (gen_proto, async_iter_proto, async_gen_proto, async_from_sync_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (
            r.generator_proto,
            r.async_iterator_proto,
            r.async_generator_proto,
            r.async_from_sync_iterator_proto,
        )
    };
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

    // %AsyncIteratorPrototype%[@@asyncIterator]() { return this; }
    let async_iter_atom = rt.atoms.intern("asyncIterator");
    let async_iter_fn = rt
        .heap
        .register_native_fn(async_iter_atom, gen_self_iterator);
    rt.heap.set_own_property_with_flags(
        async_iter_proto,
        SymbolId::ASYNC_ITERATOR.into(),
        JsValue::from_native_fn(async_iter_fn),
        PropertyFlags::BUILTIN_METHOD,
    );

    define_method(rt, async_gen_proto, "next", async_gen_next);
    define_method(rt, async_gen_proto, "return", async_gen_return);
    define_method(rt, async_gen_proto, "throw", async_gen_throw);

    define_method(rt, async_from_sync_proto, "next", async_from_sync_next);
    define_method(rt, async_from_sync_proto, "return", async_from_sync_return);
    define_method(rt, async_from_sync_proto, "throw", async_from_sync_throw);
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
    if ex != ObjectRecord::NO_EXOTIC {
        if let ExoticData::Generator(gen) = rt.heap.exotics.get(ex) {
            if !gen.is_async {
                return Ok(obj_id);
            }
        }
    }
    Err(VmError::TypeError(
        "Method called on non-Generator object".into(),
    ))
}

fn require_async_generator(this: JsValue, rt: &Runtime) -> Result<ObjectId, VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "Method called on incompatible receiver".into(),
        ));
    };
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex != ObjectRecord::NO_EXOTIC {
        if let ExoticData::Generator(gen) = rt.heap.exotics.get(ex) {
            if gen.is_async {
                return Ok(obj_id);
            }
        }
    }
    Err(VmError::TypeError(
        "Method called on non-AsyncGenerator object".into(),
    ))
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

fn async_gen_next(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let gen_id = require_async_generator(this, rt)?;
    let arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    rt.async_generator_enqueue(realm, gen_id, ResumeMode::Next(arg), arg)
}

fn async_gen_return(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let gen_id = require_async_generator(this, rt)?;
    let arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    rt.async_generator_enqueue(realm, gen_id, ResumeMode::Return(arg), arg)
}

fn async_gen_throw(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let gen_id = require_async_generator(this, rt)?;
    let arg = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    rt.async_generator_enqueue(realm, gen_id, ResumeMode::Throw(arg), arg)
}

pub fn set_generator_completed(rt: &mut Runtime, gen_id: ObjectId) {
    let ex = rt.heap.objects.get(gen_id.0).exotic;
    if ex != ObjectRecord::NO_EXOTIC {
        if let ExoticData::Generator(gen) = rt.heap.exotics.get_mut(ex) {
            gen.status = GeneratorStatus::Completed;
            gen.regs.clear();
            gen.upvalues.clear();
            gen.raw_args.clear();
            gen.suspended_upvalues.clear();
        }
    }
}

fn require_async_from_sync(this: JsValue, rt: &Runtime) -> Result<(JsValue, JsValue), VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError(
            "Method called on incompatible receiver".into(),
        ));
    };
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex != ObjectRecord::NO_EXOTIC {
        if let ExoticData::AsyncFromSyncIterator {
            iterator,
            next_method,
        } = rt.heap.exotics.get(ex)
        {
            return Ok((*iterator, *next_method));
        }
    }
    Err(VmError::TypeError(
        "Method called on incompatible receiver".into(),
    ))
}

fn reject_with_error(
    rt: &mut Runtime,
    realm: RealmId,
    promise: ObjectId,
    err: VmError,
) -> Result<JsValue, VmError> {
    let promise_val = JsValue::from_object(promise);
    let root = rt.push_root(promise_val);
    let outcome = match rt.vm_error_to_thrown_public(realm, err) {
        Ok(reason) => {
            let reason_root = rt.push_root(reason);
            reject_promise(rt, promise, reason);
            rt.pop_roots(reason_root);
            Ok(promise_val)
        }
        Err(uncatchable) => Err(uncatchable),
    };
    rt.pop_roots(root);
    outcome
}

fn async_from_sync_continuation(
    rt: &mut Runtime,
    realm: RealmId,
    iterator: JsValue,
    result: JsValue,
    close_on_rejection: bool,
) -> Result<JsValue, VmError> {
    let out = alloc_promise(rt, realm);
    let out_val = JsValue::from_object(out);
    let root = rt.push_root(out_val);
    rt.push_root(iterator);
    rt.push_root(result);
    let outcome = (|| -> Result<JsValue, VmError> {
        let done_val = match rt.get_value_prop_with_getter_key(realm, result, AtomId::DONE.into()) {
            Ok(v) => v,
            Err(err) => return reject_with_error(rt, realm, out, err),
        };
        let done = rt.is_truthy(done_val);
        let value = match rt.get_value_prop_with_getter_key(realm, result, AtomId::VALUE.into()) {
            Ok(v) => v,
            Err(err) => return reject_with_error(rt, realm, out, err),
        };
        let value_p = match promise_resolve_value(rt, realm, value) {
            Ok(p) => p,
            Err(err @ (VmError::Interrupted | VmError::OutOfMemory)) => return Err(err),
            Err(err) => return reject_with_error(rt, realm, out, err),
        };
        let value_val = JsValue::from_object(value_p);
        rt.push_root(value_val);
        let fulfill_fn = rt
            .heap
            .register_native_kind(AtomId::EMPTY, NativeKind::AsyncFromSyncOnFulfill { done });
        let fulfill_val = JsValue::from_native_fn(fulfill_fn);
        rt.push_root(fulfill_val);
        let reject_val = if !done && close_on_rejection {
            let reject_fn = rt.heap.register_native_kind(
                AtomId::EMPTY,
                NativeKind::AsyncFromSyncOnReject {
                    iterator,
                    close: true,
                },
            );
            let reject_val = JsValue::from_native_fn(reject_fn);
            rt.push_root(reject_val);
            reject_val
        } else {
            JsValue::UNDEFINED
        };
        attach_reaction(
            rt,
            value_p,
            PromiseReaction::Callback {
                on_fulfill: fulfill_val,
                on_reject: reject_val,
                target: Some(out),
                cap_resolve: JsValue::UNDEFINED,
                cap_reject: JsValue::UNDEFINED,
            },
        );
        Ok(out_val)
    })();
    rt.pop_roots(root);
    outcome
}

fn async_from_sync_next(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (iterator, next_method) = require_async_from_sync(this, rt)?;
    let call_args: &[JsValue] = if args.is_empty() { &[] } else { &args[..1] };
    let result = match rt.call_value(realm, next_method, iterator, call_args) {
        Ok(v) => v,
        Err(err) => {
            let out = alloc_promise(rt, realm);
            return reject_with_error(rt, realm, out, err);
        }
    };
    if !Runtime::is_object_like(result) {
        let out = alloc_promise(rt, realm);
        return reject_with_error(
            rt,
            realm,
            out,
            VmError::TypeError("iterator result is not an object".into()),
        );
    }
    async_from_sync_continuation(rt, realm, iterator, result, true)
}

fn async_from_sync_return(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (iterator, _) = require_async_from_sync(this, rt)?;
    let value = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let return_method =
        match rt.get_value_prop_with_getter_key(realm, iterator, AtomId::RETURN.into()) {
            Ok(v) => v,
            Err(err) => {
                let out = alloc_promise(rt, realm);
                return reject_with_error(rt, realm, out, err);
            }
        };
    if return_method.is_nullish() {
        let out = alloc_promise(rt, realm);
        let out_val = JsValue::from_object(out);
        let out_root = rt.push_root(out_val);
        let result = make_iter_result(rt, realm, value, true);
        let root = rt.push_root(result);
        let outcome = resolve_promise(rt, out, result);
        rt.pop_roots(root);
        rt.pop_roots(out_root);
        outcome?;
        return Ok(out_val);
    }
    let call_args: &[JsValue] = if args.is_empty() { &[] } else { &args[..1] };
    let result = match rt.call_value(realm, return_method, iterator, call_args) {
        Ok(v) => v,
        Err(err) => {
            let out = alloc_promise(rt, realm);
            return reject_with_error(rt, realm, out, err);
        }
    };
    if !Runtime::is_object_like(result) {
        let out = alloc_promise(rt, realm);
        return reject_with_error(
            rt,
            realm,
            out,
            VmError::TypeError("iterator result is not an object".into()),
        );
    }
    async_from_sync_continuation(rt, realm, iterator, result, false)
}

fn async_from_sync_throw(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (iterator, _) = require_async_from_sync(this, rt)?;
    let throw_method =
        match rt.get_value_prop_with_getter_key(realm, iterator, AtomId::THROW.into()) {
            Ok(v) => v,
            Err(err) => {
                let out = alloc_promise(rt, realm);
                return reject_with_error(rt, realm, out, err);
            }
        };
    if throw_method.is_nullish() {
        let out = alloc_promise(rt, realm);
        let out_val = JsValue::from_object(out);
        let out_root = rt.push_root(out_val);
        let close_result = rt.close_iterator(realm, iterator);
        let outcome = match close_result {
            Err(err) => reject_with_error(rt, realm, out, err),
            Ok(()) => reject_with_error(
                rt,
                realm,
                out,
                VmError::TypeError("iterator does not have a throw method".into()),
            ),
        };
        rt.pop_roots(out_root);
        return outcome;
    }
    let call_args: &[JsValue] = if args.is_empty() { &[] } else { &args[..1] };
    let result = match rt.call_value(realm, throw_method, iterator, call_args) {
        Ok(v) => v,
        Err(err) => {
            let out = alloc_promise(rt, realm);
            return reject_with_error(rt, realm, out, err);
        }
    };
    if !Runtime::is_object_like(result) {
        let out = alloc_promise(rt, realm);
        return reject_with_error(
            rt,
            realm,
            out,
            VmError::TypeError("iterator result is not an object".into()),
        );
    }
    async_from_sync_continuation(rt, realm, iterator, result, true)
}
