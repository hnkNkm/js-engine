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

pub fn resolve_promise(rt: &mut Runtime, promise: ObjectId, value: JsValue) {
    rt.heap.write_barrier(value);
    let ex = rt.heap.objects.get(promise.0).exotic;
    if ex == ObjectRecord::NO_EXOTIC {
        return;
    }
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
    schedule_reactions(rt, reactions, value, false);
}

pub fn reject_promise(rt: &mut Runtime, promise: ObjectId, reason: JsValue) {
    rt.heap.write_barrier(reason);
    let ex = rt.heap.objects.get(promise.0).exotic;
    if ex == ObjectRecord::NO_EXOTIC {
        return;
    }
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
    schedule_reactions(rt, reactions, reason, true);
    if notify_unhandled {
        rt.notify_promise_rejection(promise, reason, false);
    }
}

fn schedule_reactions(
    rt: &mut Runtime,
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
                    on_fulfill,
                    on_reject,
                    target,
                    settled_val,
                    is_reject,
                );
            }
            PromiseReaction::ResumeAsync { frame_id } => {
                rt.enqueue_async_resume(frame_id, settled_val, is_reject);
            }
        }
    }
}

pub fn attach_reaction(rt: &mut Runtime, promise: ObjectId, reaction: PromiseReaction) {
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
        PromiseState::Fulfilled(v) => schedule_reactions(rt, vec![reaction], v, false),
        PromiseState::Rejected(r) => {
            if notify_handled {
                rt.notify_promise_rejection(promise, r, true);
            }
            schedule_reactions(rt, vec![reaction], r, true);
        }
        PromiseState::Pending => unreachable!(),
    }
}

fn make_resolver_pair(rt: &mut Runtime, realm: RealmId, promise: ObjectId) -> (JsValue, JsValue) {
    let proto = rt.realms[realm.0 as usize].object_proto;
    let holder = rt.heap.alloc_object(Some(proto));
    rt.heap
        .set_own_property(holder, AtomId::VALUE, JsValue::from_object(promise));

    let res_fn = rt
        .heap
        .register_native_fn(AtomId::RESOLVE, internal_resolve);
    let rej_fn = rt.heap.register_native_fn(AtomId::REJECT, internal_reject);
    let rb = rt.heap.ensure_native_backing_object(res_fn, proto);
    let jb = rt.heap.ensure_native_backing_object(rej_fn, proto);
    rt.heap
        .set_own_property(rb, AtomId::VALUE, JsValue::from_object(holder));
    rt.heap
        .set_own_property(jb, AtomId::VALUE, JsValue::from_object(holder));
    (
        JsValue::from_native_fn(res_fn),
        JsValue::from_native_fn(rej_fn),
    )
}

// Note: Because each native resolver function needs distinct closure state, we store
// promise resolvers as `ExoticData::Promise` bound via JS helper objects in `ctor_promise`
// using a dedicated internal `MicrotaskJob` / `ResolveClosure` via `JsFunction` or native wrapper.
fn internal_resolve(
    _rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::UNDEFINED)
}

fn internal_reject(
    _rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::UNDEFINED)
}

fn ctor_promise(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let executor = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !executor.is_function() {
        return Err(VmError::TypeError(
            "Promise resolver must be a function".into(),
        ));
    }
    let _ = make_resolver_pair;
    let promise = alloc_promise(rt, realm);
    let p_val = JsValue::from_object(promise);
    let root_mark = rt.push_root(p_val);

    // Create distinct per-promise resolver closures using `JsValue::from_native_bound`
    // via our `Heap::alloc_bound_promise_fn` helper.
    let resolve_fn = rt.alloc_promise_settler(promise, false);
    let reject_fn = rt.alloc_promise_settler(promise, true);
    rt.push_root(resolve_fn);
    rt.push_root(reject_fn);

    let res = rt.call_value(
        realm,
        executor,
        JsValue::UNDEFINED,
        &[resolve_fn, reject_fn],
    );
    let outcome = match res {
        Ok(_) => Ok(()),
        Err(err) => match rt.vm_error_to_thrown_public(realm, err) {
            Ok(reason) => {
                reject_promise(rt, promise, reason);
                Ok(())
            }
            Err(err) => Err(err),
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
    if is_promise(rt, val).is_some() {
        return Ok(val);
    }
    let p = alloc_promise(rt, realm);
    resolve_promise(rt, p, val);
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
    let items = match rt.collect_iterable(realm, iterable) {
        Ok(v) => v,
        Err(err) => {
            let reason = rt.vm_error_to_thrown_public(realm, err)?;
            reject_promise(rt, out_promise, reason);
            rt.pop_roots(root_mark);
            return Ok(out_val);
        }
    };
    if items.is_empty() {
        let arr = rt.heap.alloc_array(Vec::new());
        resolve_promise(rt, out_promise, JsValue::from_array(arr));
        rt.pop_roots(root_mark);
        return Ok(out_val);
    }
    for &item in &items {
        rt.push_root(item);
    }
    let results = rt.heap.alloc_array(vec![JsValue::UNDEFINED; items.len()]);
    let remaining_obj = rt
        .heap
        .alloc_object(Some(rt.realms[realm.0 as usize].object_proto));
    rt.heap.set_own_property(
        remaining_obj,
        AtomId::VALUE,
        JsValue::from_int32(items.len() as i32),
    );
    rt.push_root(JsValue::from_array(results));
    rt.push_root(JsValue::from_object(remaining_obj));

    let reject_fn = rt.alloc_promise_settler(out_promise, true);
    for (i, item) in items.into_iter().enumerate() {
        let p = if let Some(pid) = is_promise(rt, item) {
            pid
        } else {
            let np = alloc_promise(rt, realm);
            resolve_promise(rt, np, item);
            np
        };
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
    rt.pop_roots(root_mark);
    Ok(out_val)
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
    let items = match rt.collect_iterable(realm, iterable) {
        Ok(v) => v,
        Err(err) => {
            let reason = rt.vm_error_to_thrown_public(realm, err)?;
            reject_promise(rt, out_promise, reason);
            rt.pop_roots(root_mark);
            return Ok(out_val);
        }
    };
    if items.is_empty() {
        let arr = rt.heap.alloc_array(Vec::new());
        resolve_promise(rt, out_promise, JsValue::from_array(arr));
        rt.pop_roots(root_mark);
        return Ok(out_val);
    }
    for &item in &items {
        rt.push_root(item);
    }
    let results = rt.heap.alloc_array(vec![JsValue::UNDEFINED; items.len()]);
    let remaining_obj = rt
        .heap
        .alloc_object(Some(rt.realms[realm.0 as usize].object_proto));
    rt.heap.set_own_property(
        remaining_obj,
        AtomId::VALUE,
        JsValue::from_int32(items.len() as i32),
    );
    rt.push_root(JsValue::from_array(results));
    rt.push_root(JsValue::from_object(remaining_obj));

    for (i, item) in items.into_iter().enumerate() {
        let p = if let Some(pid) = is_promise(rt, item) {
            pid
        } else {
            let np = alloc_promise(rt, realm);
            resolve_promise(rt, np, item);
            np
        };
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
    rt.pop_roots(root_mark);
    Ok(out_val)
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
    let items = match rt.collect_iterable(realm, iterable) {
        Ok(v) => v,
        Err(err) => {
            let reason = rt.vm_error_to_thrown_public(realm, err)?;
            reject_promise(rt, out_promise, reason);
            rt.pop_roots(root_mark);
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
        rt.pop_roots(root_mark);
        return Ok(out_val);
    }
    for &item in &items {
        rt.push_root(item);
    }
    let errors = rt.heap.alloc_array(vec![JsValue::UNDEFINED; items.len()]);
    let remaining_obj = rt
        .heap
        .alloc_object(Some(rt.realms[realm.0 as usize].object_proto));
    rt.heap.set_own_property(
        remaining_obj,
        AtomId::VALUE,
        JsValue::from_int32(items.len() as i32),
    );
    rt.push_root(JsValue::from_array(errors));
    rt.push_root(JsValue::from_object(remaining_obj));

    let resolve_fn = rt.alloc_promise_settler(out_promise, false);
    for (i, item) in items.into_iter().enumerate() {
        let p = if let Some(pid) = is_promise(rt, item) {
            pid
        } else {
            let np = alloc_promise(rt, realm);
            resolve_promise(rt, np, item);
            np
        };
        let on_reject = rt.alloc_promise_any_reject_step(errors, remaining_obj, out_promise, i);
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
    rt.pop_roots(root_mark);
    Ok(out_val)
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
    let items = match rt.collect_iterable(realm, iterable) {
        Ok(v) => v,
        Err(err) => {
            let reason = rt.vm_error_to_thrown_public(realm, err)?;
            reject_promise(rt, out_promise, reason);
            rt.pop_roots(root_mark);
            return Ok(out_val);
        }
    };
    for &item in &items {
        rt.push_root(item);
    }
    let resolve_fn = rt.alloc_promise_settler(out_promise, false);
    let reject_fn = rt.alloc_promise_settler(out_promise, true);
    for item in items {
        let p = if let Some(pid) = is_promise(rt, item) {
            pid
        } else {
            let np = alloc_promise(rt, realm);
            resolve_promise(rt, np, item);
            np
        };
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
    rt.pop_roots(root_mark);
    Ok(out_val)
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
    let resolve_fn = rt.alloc_promise_settler(promise, false);
    let reject_fn = rt.alloc_promise_settler(promise, true);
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
    match rt.call_value(realm, cb, JsValue::UNDEFINED, cb_args) {
        Ok(val) => {
            if let Some(inner) = is_promise(rt, val) {
                let res_fn = rt.alloc_promise_settler(promise, false);
                let rej_fn = rt.alloc_promise_settler(promise, true);
                attach_reaction(
                    rt,
                    inner,
                    PromiseReaction::Callback {
                        on_fulfill: res_fn,
                        on_reject: rej_fn,
                        target: None,
                    },
                );
            } else {
                resolve_promise(rt, promise, val);
            }
        }
        Err(err) => {
            let reason = rt.vm_error_to_thrown_public(realm, err)?;
            reject_promise(rt, promise, reason);
        }
    }
    rt.pop_roots(root);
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
    attach_reaction(
        rt,
        p_id,
        PromiseReaction::Callback {
            on_fulfill,
            on_reject,
            target: Some(child),
        },
    );
    Ok(JsValue::from_object(child))
}

fn proto_catch(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let on_reject = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    proto_then(rt, realm, this, &[JsValue::UNDEFINED, on_reject])
}

fn proto_finally(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let on_finally = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if !on_finally.is_function() {
        return proto_then(rt, realm, this, &[JsValue::UNDEFINED, JsValue::UNDEFINED]);
    }
    let Some(p_id) = is_promise(rt, this) else {
        return Err(VmError::TypeError(
            "Promise.prototype.finally called on non-promise".into(),
        ));
    };
    let child = alloc_promise(rt, realm);
    let (fulfill_wrap, reject_wrap) = rt.alloc_promise_finally_wrappers(on_finally, child);
    attach_reaction(
        rt,
        p_id,
        PromiseReaction::Callback {
            on_fulfill: fulfill_wrap,
            on_reject: reject_wrap,
            target: None,
        },
    );
    Ok(JsValue::from_object(child))
}
