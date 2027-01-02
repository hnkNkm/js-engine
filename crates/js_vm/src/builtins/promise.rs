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

fn static_all(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let iterable = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let out_promise = alloc_promise(rt, realm);
    let out_val = JsValue::from_object(out_promise);
    let root_mark = rt.push_root(out_val);
    let result = (|| -> Result<JsValue, VmError> {
        let items = match rt.collect_iterable(realm, iterable) {
            Ok(v) => v,
            Err(err) => {
                let reason = rt.vm_error_to_thrown_public(realm, err)?;
                reject_promise(rt, out_promise, reason);
                return Ok(out_val);
            }
        };
        if items.is_empty() {
            let arr = rt.heap.alloc_array(Vec::new());
            resolve_promise(rt, out_promise, JsValue::from_array(arr))?;
            return Ok(out_val);
        }
        let result_bytes = items
            .len()
            .checked_mul(std::mem::size_of::<JsValue>())
            .ok_or_else(|| VmError::RangeError("Invalid array length".into()))?;
        if result_bytes > crate::vm::MAX_SINGLE_ALLOC_BYTES {
            return Err(VmError::RangeError("Invalid array length".into()));
        }
        rt.ensure_heap_bytes(result_bytes)?;
        {
            let mut root_work = 0usize;
            for &item in &items {
                rt.work_step(&mut root_work)?;
                rt.push_root(item);
            }
        }
        let results = rt.heap.alloc_array(vec![JsValue::UNDEFINED; items.len()]);
        let obj_proto = rt.realms[realm.0 as usize].object_proto;
        let remaining_obj = rt.heap.alloc_object(Some(obj_proto));
        rt.heap.set_own_property(
            remaining_obj,
            AtomId::VALUE,
            JsValue::from_int32(items.len() as i32),
        );
        rt.push_root(JsValue::from_array(results));
        rt.push_root(JsValue::from_object(remaining_obj));

        let guard = rt.alloc_promise_guard(realm);
        let reject_fn = rt.alloc_promise_settler_guarded(out_promise, true, guard);
        rt.push_root(reject_fn);
        let mut work = 0usize;
        for (i, item) in items.into_iter().enumerate() {
            rt.work_step(&mut work)?;
            let p = promise_resolve_value(rt, realm, item)?;
            let on_fulfill = rt.alloc_promise_all_step(results, remaining_obj, out_promise, i);
            attach_reaction(
                rt,
                p,
                PromiseReaction::Callback {
                    on_fulfill,
                    on_reject: reject_fn,
                    target: None,
                },
            );
        }
        Ok(out_val)
    })();
    rt.pop_roots(root_mark);
    result
}

fn static_all_settled(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let iterable = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let out_promise = alloc_promise(rt, realm);
    let out_val = JsValue::from_object(out_promise);
    let root_mark = rt.push_root(out_val);
    let result = (|| -> Result<JsValue, VmError> {
        let items = match rt.collect_iterable(realm, iterable) {
            Ok(v) => v,
            Err(err) => {
                let reason = rt.vm_error_to_thrown_public(realm, err)?;
                reject_promise(rt, out_promise, reason);
                return Ok(out_val);
            }
        };
        if items.is_empty() {
            let arr = rt.heap.alloc_array(Vec::new());
            resolve_promise(rt, out_promise, JsValue::from_array(arr))?;
            return Ok(out_val);
        }
        let result_bytes = items
            .len()
            .checked_mul(std::mem::size_of::<JsValue>())
            .ok_or_else(|| VmError::RangeError("Invalid array length".into()))?;
        if result_bytes > crate::vm::MAX_SINGLE_ALLOC_BYTES {
            return Err(VmError::RangeError("Invalid array length".into()));
        }
        rt.ensure_heap_bytes(result_bytes)?;
        {
            let mut root_work = 0usize;
            for &item in &items {
                rt.work_step(&mut root_work)?;
                rt.push_root(item);
            }
        }
        let results = rt.heap.alloc_array(vec![JsValue::UNDEFINED; items.len()]);
        let obj_proto = rt.realms[realm.0 as usize].object_proto;
        let remaining_obj = rt.heap.alloc_object(Some(obj_proto));
        rt.heap.set_own_property(
            remaining_obj,
            AtomId::VALUE,
            JsValue::from_int32(items.len() as i32),
        );
        rt.push_root(JsValue::from_array(results));
        rt.push_root(JsValue::from_object(remaining_obj));

        let mut work = 0usize;
        for (i, item) in items.into_iter().enumerate() {
            rt.work_step(&mut work)?;
            let p = promise_resolve_value(rt, realm, item)?;
            let on_fulfill =
                rt.alloc_promise_all_settled_step(results, remaining_obj, out_promise, i, false);
            let on_reject =
                rt.alloc_promise_all_settled_step(results, remaining_obj, out_promise, i, true);
            attach_reaction(
                rt,
                p,
                PromiseReaction::Callback {
                    on_fulfill,
                    on_reject,
                    target: None,
                },
            );
        }
        Ok(out_val)
    })();
    rt.pop_roots(root_mark);
    result
}

fn static_any(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let iterable = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let out_promise = alloc_promise(rt, realm);
    let out_val = JsValue::from_object(out_promise);
    let root_mark = rt.push_root(out_val);
    let result = (|| -> Result<JsValue, VmError> {
        let items = match rt.collect_iterable(realm, iterable) {
            Ok(v) => v,
            Err(err) => {
                let reason = rt.vm_error_to_thrown_public(realm, err)?;
                reject_promise(rt, out_promise, reason);
                return Ok(out_val);
            }
        };
        if items.is_empty() {
            let agg = crate::builtins::error::make_aggregate_error(
                rt,
                realm,
                Vec::new(),
                "All promises were rejected",
            );
            reject_promise(rt, out_promise, agg);
            return Ok(out_val);
        }
        let result_bytes = items
            .len()
            .checked_mul(std::mem::size_of::<JsValue>())
            .ok_or_else(|| VmError::RangeError("Invalid array length".into()))?;
        if result_bytes > crate::vm::MAX_SINGLE_ALLOC_BYTES {
            return Err(VmError::RangeError("Invalid array length".into()));
        }
        rt.ensure_heap_bytes(result_bytes)?;
        {
            let mut root_work = 0usize;
            for &item in &items {
                rt.work_step(&mut root_work)?;
                rt.push_root(item);
            }
        }
        let errors = rt.heap.alloc_array(vec![JsValue::UNDEFINED; items.len()]);
        let obj_proto = rt.realms[realm.0 as usize].object_proto;
        let remaining_obj = rt.heap.alloc_object(Some(obj_proto));
        rt.heap.set_own_property(
            remaining_obj,
            AtomId::VALUE,
            JsValue::from_int32(items.len() as i32),
        );
        rt.push_root(JsValue::from_array(errors));
        rt.push_root(JsValue::from_object(remaining_obj));

        let (resolve_fn, reject_fn) = rt.alloc_promise_settler_pair(realm, out_promise);
        rt.push_root(resolve_fn);
        rt.push_root(reject_fn);
        let mut work = 0usize;
        for (i, item) in items.into_iter().enumerate() {
            rt.work_step(&mut work)?;
            let p = promise_resolve_value(rt, realm, item)?;
            let on_reject = rt.alloc_promise_any_reject_step(errors, remaining_obj, i, reject_fn);
            attach_reaction(
                rt,
                p,
                PromiseReaction::Callback {
                    on_fulfill: resolve_fn,
                    on_reject,
                    target: None,
                },
            );
        }
        Ok(out_val)
    })();
    rt.pop_roots(root_mark);
    result
}

fn static_race(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let iterable = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let out_promise = alloc_promise(rt, realm);
    let out_val = JsValue::from_object(out_promise);
    let root_mark = rt.push_root(out_val);
    let result = (|| -> Result<JsValue, VmError> {
        let items = match rt.collect_iterable(realm, iterable) {
            Ok(v) => v,
            Err(err) => {
                let reason = rt.vm_error_to_thrown_public(realm, err)?;
                reject_promise(rt, out_promise, reason);
                return Ok(out_val);
            }
        };
        {
            let mut root_work = 0usize;
            for &item in &items {
                rt.work_step(&mut root_work)?;
                rt.push_root(item);
            }
        }
        let (resolve_fn, reject_fn) = rt.alloc_promise_settler_pair(realm, out_promise);
        rt.push_root(resolve_fn);
        rt.push_root(reject_fn);
        let mut work = 0usize;
        for item in items {
            rt.work_step(&mut work)?;
            let p = promise_resolve_value(rt, realm, item)?;
            attach_reaction(
                rt,
                p,
                PromiseReaction::Callback {
                    on_fulfill: resolve_fn,
                    on_reject: reject_fn,
                    target: None,
                },
            );
        }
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
