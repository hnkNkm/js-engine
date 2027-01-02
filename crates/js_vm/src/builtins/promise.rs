use js_common::AtomId;

use crate::arena::{AsyncFrameId, ObjectId, RealmId};
use crate::builtins::{define_method, define_method_atom};
use crate::embedder::VmError;
use crate::heap::{ExoticData, ObjectRecord};
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

#[derive(Clone, Debug)]
pub enum PromiseState {
    Pending,
    Fulfilled(JsValue),
    Rejected(JsValue),
}

#[derive(Clone, Debug)]
pub enum PromiseReaction {
    Callback {
        on_fulfill: JsValue,
        on_reject: JsValue,
        target: Option<ObjectId>,
    },
    ResumeAsync {
        frame_id: AsyncFrameId,
    },
}

#[derive(Clone, Debug)]
pub struct PromiseRecord {
    pub state: PromiseState,
    pub reactions: Vec<PromiseReaction>,
    pub handled: bool,
    pub realm: RealmId,
}

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let (obj_proto, prom_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (r.object_proto, r.promise_proto)
    };

    define_method_atom(rt, prom_proto, AtomId::THEN, proto_then);
    define_method_atom(rt, prom_proto, AtomId::CATCH, proto_catch);
    define_method_atom(rt, prom_proto, AtomId::FINALLY, proto_finally);

    let ctor_id = rt.heap.register_native_ctor(AtomId::PROMISE, ctor_promise);
    let ctor_val = JsValue::from_native_fn(ctor_id);
    let backing = rt.heap.ensure_native_backing_object(ctor_id, obj_proto);
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(prom_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        prom_proto,
        AtomId::CONSTRUCTOR.into(),
        ctor_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    define_method(rt, backing, "resolve", static_resolve);
    define_method(rt, backing, "reject", static_reject);
    define_method(rt, backing, "all", static_all);
    define_method(rt, backing, "allSettled", static_all_settled);
    define_method(rt, backing, "any", static_any);
    define_method(rt, backing, "race", static_race);
    define_method(rt, backing, "withResolvers", static_with_resolvers);
    define_method(rt, backing, "try", static_try);

    rt.set_global(realm, AtomId::PROMISE, ctor_val);
}

pub fn alloc_promise(rt: &mut Runtime, realm: RealmId) -> ObjectId {
    let proto = rt.realms[realm.0 as usize].promise_proto;
    rt.heap.alloc_object_with_exotic(
        Some(proto),
        ExoticData::Promise(PromiseRecord {
            state: PromiseState::Pending,
            reactions: Vec::new(),
            handled: false,
            realm,
        }),
    )
}

pub fn is_promise(rt: &Runtime, val: JsValue) -> Option<ObjectId> {
    let obj_id = val.as_object()?;
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex == ObjectRecord::NO_EXOTIC {
        return None;
    }
    if matches!(rt.heap.exotics.get(ex), ExoticData::Promise(_)) {
        Some(obj_id)
    } else {
        None
    }
}

pub(crate) fn promise_realm(rt: &Runtime, promise: ObjectId) -> RealmId {
    let ex = rt.heap.objects.get(promise.0).exotic;
    if ex != ObjectRecord::NO_EXOTIC {
        if let ExoticData::Promise(rec) = rt.heap.exotics.get(ex) {
            return rec.realm;
        }
    }
    rt.default_realm()
}

fn promise_is_pending(rt: &Runtime, promise: ObjectId) -> bool {
    let ex = rt.heap.objects.get(promise.0).exotic;
    if ex == ObjectRecord::NO_EXOTIC {
        return false;
    }
    match rt.heap.exotics.get(ex) {
        ExoticData::Promise(rec) => matches!(rec.state, PromiseState::Pending),
        _ => false,
    }
}

fn is_object_or_function(value: JsValue) -> bool {
    value.is_object() || value.is_array() || value.is_function() || value.is_host_object()
}

fn reject_with_error(
    rt: &mut Runtime,
    realm: RealmId,
    promise: ObjectId,
    err: VmError,
) -> Result<(), VmError> {
    match rt.vm_error_to_thrown_public(realm, err) {
        Ok(reason) => {
            reject_promise(rt, promise, reason);
            Ok(())
        }
        Err(uncatchable) => Err(uncatchable),
    }
}

/// Promise Resolve Functions (ES2024 27.2.1.3.2), without the
/// `[[AlreadyResolved]]` guard (callers that expose resolving functions attach
/// a shared guard to the resolve/reject pair).
pub fn resolve_promise(rt: &mut Runtime, promise: ObjectId, value: JsValue) -> Result<(), VmError> {
    if !promise_is_pending(rt, promise) {
        return Ok(());
    }
    let realm = promise_realm(rt, promise);
    let root_mark = rt.push_root(JsValue::from_object(promise));
    rt.push_root(value);
    let result = (|| -> Result<(), VmError> {
        if value.as_object() == Some(promise) {
            return reject_with_error(
                rt,
                realm,
                promise,
                VmError::TypeError("Chaining cycle detected for promise".into()),
            );
        }
        if !is_object_or_function(value) {
            fulfill_promise(rt, promise, value);
            return Ok(());
        }
        let then_val = match rt.get_value_prop_with_getter(realm, value, AtomId::THEN) {
            Ok(v) => v,
            Err(err) => return reject_with_error(rt, realm, promise, err),
        };
        rt.push_root(then_val);
        if rt.is_callable_value(then_val) {
            rt.enqueue_promise_thenable(promise, value, then_val);
        } else {
            fulfill_promise(rt, promise, value);
        }
        Ok(())
    })();
    rt.pop_roots(root_mark);
    result
}

/// PromiseResolve(C, x) for the intrinsic Promise constructor. Returns `x`
/// unchanged when it is an engine promise from the same realm; otherwise
/// wraps it in a new promise using the resolution procedure.
pub(crate) fn promise_resolve_value(
    rt: &mut Runtime,
    realm: RealmId,
    value: JsValue,
) -> Result<ObjectId, VmError> {
    if let Some(pid) = is_promise(rt, value) {
        if promise_realm(rt, pid) == realm {
            return Ok(pid);
        }
    }
    let p = alloc_promise(rt, realm);
    resolve_promise(rt, p, value)?;
    Ok(p)
}

pub(crate) fn fulfill_promise(rt: &mut Runtime, promise: ObjectId, value: JsValue) {
    rt.heap.write_barrier(value);
    let ex = rt.heap.objects.get(promise.0).exotic;
    if ex == ObjectRecord::NO_EXOTIC {
        return;
    }
    let realm = promise_realm(rt, promise);
    let reactions = match rt.heap.exotics.get_mut(ex) {
        ExoticData::Promise(rec) => {
            if !matches!(rec.state, PromiseState::Pending) {
                return;
            }
            rec.state = PromiseState::Fulfilled(value);
            std::mem::take(&mut rec.reactions)
        }
        _ => return,
    };
    schedule_reactions(rt, realm, reactions, value, false);
}

pub fn reject_promise(rt: &mut Runtime, promise: ObjectId, reason: JsValue) {
    rt.heap.write_barrier(reason);
    let ex = rt.heap.objects.get(promise.0).exotic;
    if ex == ObjectRecord::NO_EXOTIC {
        return;
    }
    let realm = promise_realm(rt, promise);
    let (reactions, notify_unhandled) = match rt.heap.exotics.get_mut(ex) {
        ExoticData::Promise(rec) => {
            if !matches!(rec.state, PromiseState::Pending) {
                return;
            }
            rec.state = PromiseState::Rejected(reason);
            let reactions = std::mem::take(&mut rec.reactions);
            let has_reaction = !reactions.is_empty();
            rec.handled = has_reaction;
            (reactions, !has_reaction)
        }
        _ => return,
    };
    schedule_reactions(rt, realm, reactions, reason, true);
    if notify_unhandled {
        rt.notify_promise_rejection(promise, reason, false);
    }
}

fn schedule_reactions(
    rt: &mut Runtime,
    realm: RealmId,
    reactions: Vec<PromiseReaction>,
    settled_val: JsValue,
    is_reject: bool,
) {
    for r in reactions {
        match r {
            PromiseReaction::Callback {
                on_fulfill,
                on_reject,
                target,
            } => {
                rt.enqueue_microtask_reaction(
                    realm,
                    on_fulfill,
                    on_reject,
                    target,
                    settled_val,
                    is_reject,
                );
            }
            PromiseReaction::ResumeAsync { frame_id } => {
                let frame_realm = if rt.heap.async_frames.is_live(frame_id.0) {
                    rt.heap.async_frames.get(frame_id.0).realm
                } else {
                    realm
                };
                rt.enqueue_async_resume(frame_realm, frame_id, settled_val, is_reject);
            }
        }
    }
}

pub fn attach_reaction(rt: &mut Runtime, promise: ObjectId, reaction: PromiseReaction) {
    let realm = promise_realm(rt, promise);
    if let PromiseReaction::Callback {
        on_fulfill,
        on_reject,
        target,
    } = &reaction
    {
        rt.heap.write_barrier(*on_fulfill);
        rt.heap.write_barrier(*on_reject);
        if let Some(target) = target {
            rt.heap.write_barrier(JsValue::from_object(*target));
        }
    }
    let ex = rt.heap.objects.get(promise.0).exotic;
    let (state, notify_handled) = match rt.heap.exotics.get_mut(ex) {
        ExoticData::Promise(rec) => {
            if matches!(rec.state, PromiseState::Pending) {
                rec.handled = true;
                rec.reactions.push(reaction);
                return;
            }
            let notify_handled = matches!(rec.state, PromiseState::Rejected(_)) && !rec.handled;
            if notify_handled {
                rec.handled = true;
            }
            (rec.state.clone(), notify_handled)
        }
        _ => return,
    };
    match state {
        PromiseState::Fulfilled(v) => schedule_reactions(rt, realm, vec![reaction], v, false),
        PromiseState::Rejected(r) => {
            if notify_handled {
                rt.notify_promise_rejection(promise, r, true);
            }
            schedule_reactions(rt, realm, vec![reaction], r, true);
        }
        PromiseState::Pending => unreachable!(),
    }
}

fn ctor_promise(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if !rt.is_native_construct_call() {
        return Err(VmError::TypeError(
            "Promise constructor cannot be invoked without 'new'".into(),
        ));
    }
    let executor = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !rt.is_callable_value(executor) {
        return Err(VmError::TypeError(
            "Promise resolver must be a function".into(),
        ));
    }
    let promise = alloc_promise(rt, realm);
    let p_val = JsValue::from_object(promise);
    let root_mark = rt.push_root(p_val);
    let (resolve_fn, reject_fn) = rt.alloc_promise_settler_pair(realm, promise);
    rt.push_root(resolve_fn);
    rt.push_root(reject_fn);

    let outcome = match rt.call_value(
        realm,
        executor,
        JsValue::UNDEFINED,
        &[resolve_fn, reject_fn],
    ) {
        Ok(_) => Ok(()),
        Err(err) => match rt.vm_error_to_thrown_public(realm, err) {
            Ok(reason) => {
                let reject_root = rt.push_root(reason);
                // Route through the guarded reject function so an exception
                // thrown after `resolve(thenable)` does not override resolution.
                let res = rt.call_value(realm, reject_fn, JsValue::UNDEFINED, &[reason]);
                rt.pop_roots(reject_root);
                res.map(|_| ())
            }
            Err(uncatchable) => Err(uncatchable),
        },
    };
    rt.pop_roots(root_mark);
    outcome?;
    Ok(p_val)
}

fn static_resolve(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let p = promise_resolve_value(rt, realm, val)?;
    Ok(JsValue::from_object(p))
}

fn static_reject(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let reason = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let p = alloc_promise(rt, realm);
    reject_promise(rt, p, reason);
    Ok(JsValue::from_object(p))
}

fn reject_combinator_error(
    rt: &mut Runtime,
    realm: RealmId,
    out_promise: ObjectId,
    err: VmError,
) -> Result<(), VmError> {
    match rt.vm_error_to_thrown_public(realm, err) {
        Ok(reason) => {
            let root = rt.push_root(reason);
            reject_promise(rt, out_promise, reason);
            rt.pop_roots(root);
            Ok(())
        }
        Err(uncatchable) => Err(uncatchable),
    }
}

fn close_iterator_and_reject(
    rt: &mut Runtime,
    realm: RealmId,
    iter: JsValue,
    out_promise: ObjectId,
    err: VmError,
) -> Result<bool, VmError> {
    let reason = rt.vm_error_to_thrown_public(realm, err)?;
    let root = rt.push_root(reason);
    let _ = rt.close_iterator(realm, iter);
    reject_promise(rt, out_promise, reason);
    rt.pop_roots(root);
    Ok(false)
}

/// Shared streaming iteration for `Promise.all`, `allSettled`, `any`, and
/// `race`. Resolves the constructor's `resolve` method once, iterates the
/// iterable lazily, and rejects the output promise promptly when `resolve`,
/// `then`, or iteration fails. Returns `Ok(true)` when the iterator completed
/// normally (callers then release the remaining-elements sentinel).
fn perform_promise_combinator<F>(
    rt: &mut Runtime,
    realm: RealmId,
    this_val: JsValue,
    iterable: JsValue,
    out_promise: ObjectId,
    mut make_callbacks: F,
) -> Result<bool, VmError>
where
    F: FnMut(&mut Runtime, usize) -> (JsValue, JsValue),
{
    let root_mark = rt.push_root(JsValue::from_object(out_promise));
    let result = (|| -> Result<bool, VmError> {
        let resolve_fn =
            match rt.get_value_prop_with_getter_key(realm, this_val, AtomId::RESOLVE.into()) {
                Ok(v) => v,
                Err(err) => {
                    reject_combinator_error(rt, realm, out_promise, err)?;
                    return Ok(false);
                }
            };
        rt.push_root(resolve_fn);
        if !rt.is_callable_value(resolve_fn) {
            reject_combinator_error(
                rt,
                realm,
                out_promise,
                VmError::TypeError("Promise resolve is not callable".into()),
            )?;
            return Ok(false);
        }
        let iter = match rt.create_iterator(realm, iterable) {
            Ok(v) => v,
            Err(err) => {
                reject_combinator_error(rt, realm, out_promise, err)?;
                return Ok(false);
            }
        };
        rt.push_root(iter);
        let mut work = 0usize;
        let mut index = 0usize;
        loop {
            rt.alloc_work_step(&mut work)?;
            let (value, done) = match rt.iterator_next(realm, iter) {
                Ok(v) => v,
                Err(err) => {
                    reject_combinator_error(rt, realm, out_promise, err)?;
                    return Ok(false);
                }
            };
            if done {
                break;
            }
            let value_root = rt.push_root(value);
            let next_promise = match rt.call_value(realm, resolve_fn, this_val, &[value]) {
                Ok(v) => v,
                Err(err) => {
                    rt.pop_roots(value_root);
                    return close_iterator_and_reject(rt, realm, iter, out_promise, err);
                }
            };
            rt.pop_roots(value_root);
            if !is_object_or_function(next_promise) {
                return close_iterator_and_reject(
                    rt,
                    realm,
                    iter,
                    out_promise,
                    VmError::TypeError("Promise resolve returned a non-object".into()),
                );
            }
            let next_root = rt.push_root(next_promise);
            let (on_fulfill, on_reject) = make_callbacks(rt, index);
            rt.push_root(on_fulfill);
            rt.push_root(on_reject);
            let outcome = (|| -> Result<(), VmError> {
                let then_fn =
                    rt.get_value_prop_with_getter_key(realm, next_promise, AtomId::THEN.into())?;
                if !rt.is_callable_value(then_fn) {
                    return Err(VmError::TypeError("Promise then is not callable".into()));
                }
                let then_root = rt.push_root(then_fn);
                let call = rt.call_value(realm, then_fn, next_promise, &[on_fulfill, on_reject]);
                rt.pop_roots(then_root);
                call.map(|_| ())
            })();
            rt.pop_roots(next_root);
            if let Err(err) = outcome {
                return close_iterator_and_reject(rt, realm, iter, out_promise, err);
            }
            index += 1;
        }
        Ok(true)
    })();
    rt.pop_roots(root_mark);
    result
}

fn static_all(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if !rt.is_constructor_value(this) {
        return Err(VmError::TypeError(
            "Promise.all called on a non-constructor".into(),
        ));
    }
    let iterable = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let out_promise = alloc_promise(rt, realm);
    let out_val = JsValue::from_object(out_promise);
    let root_mark = rt.push_root(out_val);
    let result = (|| -> Result<JsValue, VmError> {
        let results = rt.heap.alloc_array(Vec::new());
        let results_val = JsValue::from_array(results);
        rt.push_root(results_val);
        let obj_proto = rt.realms[realm.0 as usize].object_proto;
        let remaining_obj = rt.heap.alloc_object(Some(obj_proto));
        rt.heap
            .set_own_property(remaining_obj, AtomId::VALUE, JsValue::from_int32(1));
        rt.push_root(JsValue::from_object(remaining_obj));
        let guard = rt.alloc_promise_guard(realm);
        let reject_fn = rt.alloc_promise_settler_guarded(out_promise, true, guard);
        rt.push_root(reject_fn);
        let completed =
            perform_promise_combinator(rt, realm, this, iterable, out_promise, |rt, index| {
                let left = rt
                    .heap
                    .get_property(remaining_obj, AtomId::VALUE)
                    .as_int32()
                    .unwrap_or(0);
                rt.heap.set_own_property(
                    remaining_obj,
                    AtomId::VALUE,
                    JsValue::from_int32(left + 1),
                );
                let step = rt.alloc_promise_all_step(results, remaining_obj, out_promise, index);
                (step, reject_fn)
            })?;
        if completed {
            let left = rt
                .heap
                .get_property(remaining_obj, AtomId::VALUE)
                .as_int32()
                .unwrap_or(1)
                - 1;
            rt.heap
                .set_own_property(remaining_obj, AtomId::VALUE, JsValue::from_int32(left));
            if left == 0 {
                resolve_promise(rt, out_promise, results_val)?;
            }
        }
        Ok(out_val)
    })();
    rt.pop_roots(root_mark);
    result
}

fn static_all_settled(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if !rt.is_constructor_value(this) {
        return Err(VmError::TypeError(
            "Promise.allSettled called on a non-constructor".into(),
        ));
    }
    let iterable = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let out_promise = alloc_promise(rt, realm);
    let out_val = JsValue::from_object(out_promise);
    let root_mark = rt.push_root(out_val);
    let result = (|| -> Result<JsValue, VmError> {
        let results = rt.heap.alloc_array(Vec::new());
        let results_val = JsValue::from_array(results);
        rt.push_root(results_val);
        let obj_proto = rt.realms[realm.0 as usize].object_proto;
        let remaining_obj = rt.heap.alloc_object(Some(obj_proto));
        rt.heap
            .set_own_property(remaining_obj, AtomId::VALUE, JsValue::from_int32(1));
        rt.push_root(JsValue::from_object(remaining_obj));
        let completed =
            perform_promise_combinator(rt, realm, this, iterable, out_promise, |rt, index| {
                let left = rt
                    .heap
                    .get_property(remaining_obj, AtomId::VALUE)
                    .as_int32()
                    .unwrap_or(0);
                rt.heap.set_own_property(
                    remaining_obj,
                    AtomId::VALUE,
                    JsValue::from_int32(left + 1),
                );
                let on_fulfill = rt.alloc_promise_all_settled_step(
                    results,
                    remaining_obj,
                    out_promise,
                    index,
                    false,
                );
                let root = rt.push_root(on_fulfill);
                let on_reject = rt.alloc_promise_all_settled_step(
                    results,
                    remaining_obj,
                    out_promise,
                    index,
                    true,
                );
                rt.pop_roots(root);
                (on_fulfill, on_reject)
            })?;
        if completed {
            let left = rt
                .heap
                .get_property(remaining_obj, AtomId::VALUE)
                .as_int32()
                .unwrap_or(1)
                - 1;
            rt.heap
                .set_own_property(remaining_obj, AtomId::VALUE, JsValue::from_int32(left));
            if left == 0 {
                resolve_promise(rt, out_promise, results_val)?;
            }
        }
        Ok(out_val)
    })();
    rt.pop_roots(root_mark);
    result
}

fn static_any(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if !rt.is_constructor_value(this) {
        return Err(VmError::TypeError(
            "Promise.any called on a non-constructor".into(),
        ));
    }
    let iterable = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let out_promise = alloc_promise(rt, realm);
    let out_val = JsValue::from_object(out_promise);
    let root_mark = rt.push_root(out_val);
    let result = (|| -> Result<JsValue, VmError> {
        let errors = rt.heap.alloc_array(Vec::new());
        let errors_val = JsValue::from_array(errors);
        rt.push_root(errors_val);
        let obj_proto = rt.realms[realm.0 as usize].object_proto;
        let remaining_obj = rt.heap.alloc_object(Some(obj_proto));
        rt.heap
            .set_own_property(remaining_obj, AtomId::VALUE, JsValue::from_int32(1));
        rt.push_root(JsValue::from_object(remaining_obj));
        let (resolve_fn, reject_fn) = rt.alloc_promise_settler_pair(realm, out_promise);
        rt.push_root(resolve_fn);
        rt.push_root(reject_fn);
        let completed =
            perform_promise_combinator(rt, realm, this, iterable, out_promise, |rt, index| {
                let left = rt
                    .heap
                    .get_property(remaining_obj, AtomId::VALUE)
                    .as_int32()
                    .unwrap_or(0);
                rt.heap.set_own_property(
                    remaining_obj,
                    AtomId::VALUE,
                    JsValue::from_int32(left + 1),
                );
                let on_reject =
                    rt.alloc_promise_any_reject_step(errors, remaining_obj, index, reject_fn);
                (resolve_fn, on_reject)
            })?;
        if completed {
            let left = rt
                .heap
                .get_property(remaining_obj, AtomId::VALUE)
                .as_int32()
                .unwrap_or(1)
                - 1;
            rt.heap
                .set_own_property(remaining_obj, AtomId::VALUE, JsValue::from_int32(left));
            if left == 0 {
                let errs = rt.heap.arrays.get(errors.0).elements.clone();
                let agg = crate::builtins::error::make_aggregate_error(
                    rt,
                    realm,
                    errs,
                    "All promises were rejected",
                );
                reject_promise(rt, out_promise, agg);
            }
        }
        Ok(out_val)
    })();
    rt.pop_roots(root_mark);
    result
}

fn static_race(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if !rt.is_constructor_value(this) {
        return Err(VmError::TypeError(
            "Promise.race called on a non-constructor".into(),
        ));
    }
    let iterable = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let out_promise = alloc_promise(rt, realm);
    let out_val = JsValue::from_object(out_promise);
    let root_mark = rt.push_root(out_val);
    let result = (|| -> Result<JsValue, VmError> {
        let (resolve_fn, reject_fn) = rt.alloc_promise_settler_pair(realm, out_promise);
        rt.push_root(resolve_fn);
        rt.push_root(reject_fn);
        perform_promise_combinator(rt, realm, this, iterable, out_promise, |_rt, _index| {
            (resolve_fn, reject_fn)
        })?;
        Ok(out_val)
    })();
    rt.pop_roots(root_mark);
    result
}

fn static_with_resolvers(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let promise = alloc_promise(rt, realm);
    let p_val = JsValue::from_object(promise);
    let root = rt.push_root(p_val);
    let (resolve_fn, reject_fn) = rt.alloc_promise_settler_pair(realm, promise);
    rt.push_root(resolve_fn);
    rt.push_root(reject_fn);
    let proto = rt.realms[realm.0 as usize].object_proto;
    let obj = rt.heap.alloc_object(Some(proto));
    let prom_atom = rt.atoms.intern("promise");
    rt.heap.set_own_property(obj, prom_atom, p_val);
    rt.heap.set_own_property(obj, AtomId::RESOLVE, resolve_fn);
    rt.heap.set_own_property(obj, AtomId::REJECT, reject_fn);
    rt.pop_roots(root);
    Ok(JsValue::from_object(obj))
}

fn static_try(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let cb_args = if args.len() > 1 { &args[1..] } else { &[] };
    let promise = alloc_promise(rt, realm);
    let p_val = JsValue::from_object(promise);
    let root = rt.push_root(p_val);
    let outcome = match rt.call_value(realm, cb, JsValue::UNDEFINED, cb_args) {
        Ok(val) => resolve_promise(rt, promise, val),
        Err(err) => match rt.vm_error_to_thrown_public(realm, err) {
            Ok(reason) => {
                reject_promise(rt, promise, reason);
                Ok(())
            }
            Err(uncatchable) => Err(uncatchable),
        },
    };
    rt.pop_roots(root);
    outcome?;
    Ok(p_val)
}

fn proto_then(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(p_id) = is_promise(rt, this) else {
        return Err(VmError::TypeError(
            "Promise.prototype.then called on non-promise".into(),
        ));
    };
    let on_fulfill = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let on_reject = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    let child = alloc_promise(rt, realm);
    let child_val = JsValue::from_object(child);
    let root_mark = rt.push_root(child_val);
    rt.push_root(on_fulfill);
    rt.push_root(on_reject);
    attach_reaction(
        rt,
        p_id,
        PromiseReaction::Callback {
            on_fulfill,
            on_reject,
            target: Some(child),
        },
    );
    rt.pop_roots(root_mark);
    Ok(child_val)
}

fn proto_catch(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let on_reject = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let root_mark = rt.push_root(this);
    rt.push_root(on_reject);
    let result = (|| -> Result<JsValue, VmError> {
        let then_method = rt.get_value_prop_with_getter(realm, this, AtomId::THEN)?;
        rt.push_root(then_method);
        if !rt.is_callable_value(then_method) {
            return Err(VmError::TypeError(
                "Promise.prototype.catch requires a callable 'then'".into(),
            ));
        }
        rt.call_value(realm, then_method, this, &[JsValue::UNDEFINED, on_reject])
    })();
    rt.pop_roots(root_mark);
    result
}

fn proto_finally(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let on_finally = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !rt.is_callable_value(on_finally) {
        return proto_then(rt, realm, this, &[on_finally, on_finally]);
    }
    let Some(p_id) = is_promise(rt, this) else {
        return Err(VmError::TypeError(
            "Promise.prototype.finally called on non-promise".into(),
        ));
    };
    let child = alloc_promise(rt, realm);
    let child_val = JsValue::from_object(child);
    let root_mark = rt.push_root(child_val);
    rt.push_root(on_finally);
    let (fulfill_wrap, reject_wrap) = rt.alloc_promise_finally_wrappers(on_finally, child);
    rt.push_root(fulfill_wrap);
    rt.push_root(reject_wrap);
    attach_reaction(
        rt,
        p_id,
        PromiseReaction::Callback {
            on_fulfill: fulfill_wrap,
            on_reject: reject_wrap,
            target: None,
        },
    );
    rt.pop_roots(root_mark);
    Ok(child_val)
}
