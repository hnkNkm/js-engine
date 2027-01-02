use js_common::AtomId;

use crate::arena::{AsyncFrameId, ObjectId, RealmId, SymbolId};
use crate::builtins::define_method_with_length;
use crate::embedder::VmError;
use crate::heap::{ExoticData, NativeKind, ObjectRecord};
use crate::shape::{PropKey, PropertyFlags};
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
        /// Direct engine-promise target used by internal reactions that do not
        /// go through a user-visible capability.
        target: Option<ObjectId>,
        /// When set (callable), reaction settlement invokes these capability
        /// functions instead of mutating `target` directly.
        cap_resolve: JsValue,
        cap_reject: JsValue,
    },
    ResumeAsync {
        frame_id: AsyncFrameId,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct PromiseCapability {
    pub promise: JsValue,
    pub resolve: JsValue,
    pub reject: JsValue,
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

    define_method_with_length(rt, prom_proto, "then", proto_then, 2);
    define_method_with_length(rt, prom_proto, "catch", proto_catch, 1);
    define_method_with_length(rt, prom_proto, "finally", proto_finally, 1);

    let ctor_id = rt.heap.register_native_ctor(AtomId::PROMISE, ctor_promise);
    rt.heap.set_native_fn_length(ctor_id, 1);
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
    define_method_with_length(rt, backing, "resolve", static_resolve, 1);
    define_method_with_length(rt, backing, "reject", static_reject, 1);
    define_method_with_length(rt, backing, "all", static_all, 1);
    define_method_with_length(rt, backing, "allSettled", static_all_settled, 1);
    define_method_with_length(rt, backing, "any", static_any, 1);
    define_method_with_length(rt, backing, "race", static_race, 1);
    define_method_with_length(rt, backing, "withResolvers", static_with_resolvers, 0);
    define_method_with_length(rt, backing, "try", static_try, 1);
    let species_getter = rt.heap.register_native_fn(AtomId::SPECIES, species_getter);
    rt.heap.define_accessor_with_flags(
        backing,
        crate::shape::PropKey::Symbol(crate::arena::SymbolId::SPECIES),
        Some(JsValue::from_native_fn(species_getter)),
        None,
        PropertyFlags(PropertyFlags::CONFIGURABLE | PropertyFlags::ACCESSOR),
    );

    rt.realms[realm.0 as usize].promise_ctor = ctor_val;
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
        let constructor =
            rt.get_value_prop_with_getter_key(realm, value, AtomId::CONSTRUCTOR.into())?;
        let intrinsic = rt.realms[realm.0 as usize].promise_ctor;
        if constructor == intrinsic {
            return Ok(pid);
        }
    }
    let p = alloc_promise(rt, realm);
    resolve_promise(rt, p, value)?;
    Ok(p)
}

fn species_getter(
    _rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(this)
}

/// SpeciesConstructor(O, defaultConstructor)
pub(crate) fn species_constructor(
    rt: &mut Runtime,
    realm: RealmId,
    obj: JsValue,
    default_ctor: JsValue,
) -> Result<JsValue, VmError> {
    let ctor = rt.get_value_prop_with_getter_key(realm, obj, AtomId::CONSTRUCTOR.into())?;
    if ctor.is_undefined() {
        return Ok(default_ctor);
    }
    if !is_object_or_function(ctor) {
        return Err(VmError::TypeError(
            "Promise constructor property is not an object".into(),
        ));
    }
    let root = rt.push_root(ctor);
    let outcome = (|| -> Result<JsValue, VmError> {
        let species =
            rt.get_value_prop_with_getter_key(realm, ctor, PropKey::Symbol(SymbolId::SPECIES))?;
        if species.is_nullish() {
            return Ok(default_ctor);
        }
        if rt.is_constructor_value(species) {
            return Ok(species);
        }
        Err(VmError::TypeError(
            "Promise species is not a constructor".into(),
        ))
    })();
    rt.pop_roots(root);
    outcome
}

fn call_capability_function(
    rt: &mut Runtime,
    realm: RealmId,
    func: JsValue,
    arg: JsValue,
) -> Result<(), VmError> {
    let root = rt.push_root(func);
    rt.push_root(arg);
    let outcome = rt.call_value(realm, func, JsValue::UNDEFINED, &[arg]);
    rt.pop_roots(root);
    outcome.map(|_| ())
}

fn reject_capability(
    rt: &mut Runtime,
    realm: RealmId,
    capability: PromiseCapability,
    err: VmError,
) -> Result<(), VmError> {
    match rt.vm_error_to_thrown_public(realm, err) {
        Ok(reason) => call_capability_function(rt, realm, capability.reject, reason),
        Err(uncatchable) => Err(uncatchable),
    }
}

/// NewPromiseCapability(C)
pub(crate) fn new_promise_capability(
    rt: &mut Runtime,
    realm: RealmId,
    ctor: JsValue,
) -> Result<PromiseCapability, VmError> {
    if !rt.is_constructor_value(ctor) {
        return Err(VmError::TypeError(
            "Promise capability constructor is not a constructor".into(),
        ));
    }
    if ctor == rt.realms[realm.0 as usize].promise_ctor {
        let promise = alloc_promise(rt, realm);
        let promise_val = JsValue::from_object(promise);
        let root = rt.push_root(promise_val);
        let (resolve, reject) = rt.alloc_promise_settler_pair(realm, promise);
        rt.push_root(resolve);
        rt.push_root(reject);
        rt.pop_roots(root);
        return Ok(PromiseCapability {
            promise: promise_val,
            resolve,
            reject,
        });
    }
    let root = rt.push_root(ctor);
    let outcome = (|| -> Result<PromiseCapability, VmError> {
        let obj_proto = rt.realms[realm.0 as usize].object_proto;
        let holder = rt.heap.alloc_object(Some(obj_proto));
        let holder_val = JsValue::from_object(holder);
        rt.push_root(holder_val);
        let resolve_atom = rt.atoms.intern("\0promise_cap_resolve");
        let reject_atom = rt.atoms.intern("\0promise_cap_reject");
        rt.heap
            .set_own_property(holder, resolve_atom, JsValue::UNDEFINED);
        rt.heap
            .set_own_property(holder, reject_atom, JsValue::UNDEFINED);
        let executor_id = rt.heap.register_native_kind(
            AtomId::EMPTY,
            NativeKind::PromiseCapabilityExecutor { holder },
        );
        let executor = JsValue::from_native_fn(executor_id);
        rt.push_root(executor);
        let promise = rt.construct_value(realm, ctor, &[executor])?;
        rt.push_root(promise);
        let resolve = rt.heap.get_property(holder, resolve_atom);
        let reject = rt.heap.get_property(holder, reject_atom);
        rt.push_root(resolve);
        rt.push_root(reject);
        if !rt.is_callable_value(resolve) || !rt.is_callable_value(reject) {
            return Err(VmError::TypeError(
                "Promise capability resolve/reject is not callable".into(),
            ));
        }
        Ok(PromiseCapability {
            promise,
            resolve,
            reject,
        })
    })();
    rt.pop_roots(root);
    outcome
}

/// PromiseResolve(C, x) for an arbitrary constructor C.
pub(crate) fn promise_resolve_with_constructor(
    rt: &mut Runtime,
    realm: RealmId,
    ctor: JsValue,
    value: JsValue,
) -> Result<JsValue, VmError> {
    let root = rt.push_root(value);
    let outcome = (|| -> Result<JsValue, VmError> {
        if is_promise(rt, value).is_some() {
            let ctor_prop =
                rt.get_value_prop_with_getter_key(realm, value, AtomId::CONSTRUCTOR.into())?;
            if ctor_prop == ctor {
                return Ok(value);
            }
        }
        let capability = new_promise_capability(rt, realm, ctor)?;
        let cap_root = rt.push_root(capability.promise);
        rt.push_root(capability.resolve);
        rt.push_root(capability.reject);
        let call_outcome = call_capability_function(rt, realm, capability.resolve, value);
        rt.pop_roots(cap_root);
        call_outcome?;
        Ok(capability.promise)
    })();
    rt.pop_roots(root);
    outcome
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
                cap_resolve,
                cap_reject,
            } => {
                rt.enqueue_microtask_reaction(
                    realm,
                    on_fulfill,
                    on_reject,
                    target,
                    cap_resolve,
                    cap_reject,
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
        cap_resolve,
        cap_reject,
    } = &reaction
    {
        rt.heap.write_barrier(*on_fulfill);
        rt.heap.write_barrier(*on_reject);
        rt.heap.write_barrier(*cap_resolve);
        rt.heap.write_barrier(*cap_reject);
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
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if !rt.is_constructor_value(this) {
        return Err(VmError::TypeError(
            "Promise.resolve called on a non-constructor".into(),
        ));
    }
    let val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    promise_resolve_with_constructor(rt, realm, this, val)
}

fn static_reject(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if !rt.is_constructor_value(this) {
        return Err(VmError::TypeError(
            "Promise.reject called on a non-constructor".into(),
        ));
    }
    let reason = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let capability = new_promise_capability(rt, realm, this)?;
    let root = rt.push_root(capability.promise);
    rt.push_root(capability.resolve);
    rt.push_root(capability.reject);
    let outcome = call_capability_function(rt, realm, capability.reject, reason);
    rt.pop_roots(root);
    outcome?;
    Ok(capability.promise)
}

fn close_iterator_and_reject(
    rt: &mut Runtime,
    realm: RealmId,
    iter: JsValue,
    capability: PromiseCapability,
    err: VmError,
) -> Result<bool, VmError> {
    let reason = rt.vm_error_to_thrown_public(realm, err)?;
    let root = rt.push_root(reason);
    let _ = rt.close_iterator(realm, iter);
    let outcome = call_capability_function(rt, realm, capability.reject, reason);
    rt.pop_roots(root);
    outcome?;
    Ok(false)
}

/// Shared streaming iteration for `Promise.all`, `allSettled`, `any`, and
/// `race`. Resolves the constructor's `resolve` method once, iterates the
/// iterable lazily, and rejects the capability promptly when `resolve`,
/// `then`, or iteration fails. Returns `Ok(true)` when the iterator completed
/// normally (callers then release the remaining-elements sentinel).
fn perform_promise_combinator<F>(
    rt: &mut Runtime,
    realm: RealmId,
    this_val: JsValue,
    iterable: JsValue,
    capability: PromiseCapability,
    mut make_callbacks: F,
) -> Result<bool, VmError>
where
    F: FnMut(&mut Runtime, usize) -> (JsValue, JsValue),
{
    let root_mark = rt.push_root(capability.promise);
    rt.push_root(capability.resolve);
    rt.push_root(capability.reject);
    let result = (|| -> Result<bool, VmError> {
        let resolve_fn =
            match rt.get_value_prop_with_getter_key(realm, this_val, AtomId::RESOLVE.into()) {
                Ok(v) => v,
                Err(err) => {
                    reject_capability(rt, realm, capability, err)?;
                    return Ok(false);
                }
            };
        rt.push_root(resolve_fn);
        if !rt.is_callable_value(resolve_fn) {
            reject_capability(
                rt,
                realm,
                capability,
                VmError::TypeError("Promise resolve is not callable".into()),
            )?;
            return Ok(false);
        }
        let iter = match rt.create_iterator(realm, iterable) {
            Ok(v) => v,
            Err(err) => {
                reject_capability(rt, realm, capability, err)?;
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
                    reject_capability(rt, realm, capability, err)?;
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
                    return close_iterator_and_reject(rt, realm, iter, capability, err);
                }
            };
            rt.pop_roots(value_root);
            if !is_object_or_function(next_promise) {
                return close_iterator_and_reject(
                    rt,
                    realm,
                    iter,
                    capability,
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
                return close_iterator_and_reject(rt, realm, iter, capability, err);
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
    let capability = new_promise_capability(rt, realm, this)?;
    let root_mark = rt.push_root(capability.promise);
    rt.push_root(capability.resolve);
    rt.push_root(capability.reject);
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
            perform_promise_combinator(rt, realm, this, iterable, capability, |rt, index| {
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
                let step = rt.alloc_promise_all_step(
                    realm,
                    results,
                    remaining_obj,
                    capability.resolve,
                    index,
                );
                (step, capability.reject)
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
                if let Err(err) =
                    call_capability_function(rt, realm, capability.resolve, results_val)
                {
                    reject_capability(rt, realm, capability, err)?;
                }
            }
        }
        Ok(capability.promise)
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
    let capability = new_promise_capability(rt, realm, this)?;
    let root_mark = rt.push_root(capability.promise);
    rt.push_root(capability.resolve);
    rt.push_root(capability.reject);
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
            perform_promise_combinator(rt, realm, this, iterable, capability, |rt, index| {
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
                    realm,
                    results,
                    remaining_obj,
                    capability.resolve,
                    index,
                    false,
                );
                let root = rt.push_root(on_fulfill);
                let on_reject = rt.alloc_promise_all_settled_step(
                    realm,
                    results,
                    remaining_obj,
                    capability.resolve,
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
                if let Err(err) =
                    call_capability_function(rt, realm, capability.resolve, results_val)
                {
                    reject_capability(rt, realm, capability, err)?;
                }
            }
        }
        Ok(capability.promise)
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
    let capability = new_promise_capability(rt, realm, this)?;
    let root_mark = rt.push_root(capability.promise);
    rt.push_root(capability.resolve);
    rt.push_root(capability.reject);
    let result = (|| -> Result<JsValue, VmError> {
        let errors = rt.heap.alloc_array(Vec::new());
        let errors_val = JsValue::from_array(errors);
        rt.push_root(errors_val);
        let obj_proto = rt.realms[realm.0 as usize].object_proto;
        let remaining_obj = rt.heap.alloc_object(Some(obj_proto));
        rt.heap
            .set_own_property(remaining_obj, AtomId::VALUE, JsValue::from_int32(1));
        rt.push_root(JsValue::from_object(remaining_obj));
        let completed =
            perform_promise_combinator(rt, realm, this, iterable, capability, |rt, index| {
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
                let on_reject = rt.alloc_promise_any_reject_step(
                    realm,
                    errors,
                    remaining_obj,
                    index,
                    capability.reject,
                );
                (capability.resolve, on_reject)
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
                call_capability_function(rt, realm, capability.reject, agg)?;
            }
        }
        Ok(capability.promise)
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
    let capability = new_promise_capability(rt, realm, this)?;
    let root_mark = rt.push_root(capability.promise);
    rt.push_root(capability.resolve);
    rt.push_root(capability.reject);
    let result = (|| -> Result<JsValue, VmError> {
        perform_promise_combinator(rt, realm, this, iterable, capability, |_rt, _index| {
            (capability.resolve, capability.reject)
        })?;
        Ok(capability.promise)
    })();
    rt.pop_roots(root_mark);
    result
}

fn static_with_resolvers(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    if !rt.is_constructor_value(this) {
        return Err(VmError::TypeError(
            "Promise.withResolvers called on a non-constructor".into(),
        ));
    }
    let capability = new_promise_capability(rt, realm, this)?;
    let root = rt.push_root(capability.promise);
    rt.push_root(capability.resolve);
    rt.push_root(capability.reject);
    let proto = rt.realms[realm.0 as usize].object_proto;
    let obj = rt.heap.alloc_object(Some(proto));
    let prom_atom = rt.atoms.intern("promise");
    rt.heap.set_own_property(obj, prom_atom, capability.promise);
    rt.heap
        .set_own_property(obj, AtomId::RESOLVE, capability.resolve);
    rt.heap
        .set_own_property(obj, AtomId::REJECT, capability.reject);
    rt.pop_roots(root);
    Ok(JsValue::from_object(obj))
}

fn static_try(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    if !rt.is_constructor_value(this) {
        return Err(VmError::TypeError(
            "Promise.try called on a non-constructor".into(),
        ));
    }
    let cb = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let cb_args = if args.len() > 1 { &args[1..] } else { &[] };
    let capability = new_promise_capability(rt, realm, this)?;
    let root = rt.push_root(capability.promise);
    rt.push_root(capability.resolve);
    rt.push_root(capability.reject);
    let outcome = match rt.call_value(realm, cb, JsValue::UNDEFINED, cb_args) {
        Ok(val) => call_capability_function(rt, realm, capability.resolve, val),
        Err(err) => match rt.vm_error_to_thrown_public(realm, err) {
            Ok(reason) => call_capability_function(rt, realm, capability.reject, reason),
            Err(uncatchable) => Err(uncatchable),
        },
    };
    rt.pop_roots(root);
    outcome?;
    Ok(capability.promise)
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
    let default_ctor = rt.realms[realm.0 as usize].promise_ctor;
    let ctor = species_constructor(rt, realm, this, default_ctor)?;
    let ctor_root = rt.push_root(ctor);
    let capability = match new_promise_capability(rt, realm, ctor) {
        Ok(capability) => capability,
        Err(err) => {
            rt.pop_roots(ctor_root);
            return Err(err);
        }
    };
    rt.pop_roots(ctor_root);
    let root_mark = rt.push_root(capability.promise);
    rt.push_root(capability.resolve);
    rt.push_root(capability.reject);
    rt.push_root(on_fulfill);
    rt.push_root(on_reject);
    attach_reaction(
        rt,
        p_id,
        PromiseReaction::Callback {
            on_fulfill,
            on_reject,
            target: None,
            cap_resolve: capability.resolve,
            cap_reject: capability.reject,
        },
    );
    rt.pop_roots(root_mark);
    Ok(capability.promise)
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
    let default_ctor = rt.realms[realm.0 as usize].promise_ctor;
    let ctor = species_constructor(rt, realm, this, default_ctor)?;
    let root_mark = rt.push_root(this);
    rt.push_root(on_finally);
    rt.push_root(ctor);
    let result = (|| -> Result<JsValue, VmError> {
        let then_method = rt.get_value_prop_with_getter_key(realm, this, AtomId::THEN.into())?;
        rt.push_root(then_method);
        if !rt.is_callable_value(then_method) {
            return Err(VmError::TypeError(
                "Promise.prototype.finally requires a callable 'then'".into(),
            ));
        }
        let (then_finally, catch_finally) = if rt.is_callable_value(on_finally) {
            let f_id = rt.heap.register_native_kind(
                AtomId::FINALLY,
                NativeKind::PromiseFinallyClosure {
                    callback: on_finally,
                    ctor,
                    is_reject: false,
                },
            );
            let then_finally = JsValue::from_native_fn(f_id);
            rt.push_root(then_finally);
            let r_id = rt.heap.register_native_kind(
                AtomId::FINALLY,
                NativeKind::PromiseFinallyClosure {
                    callback: on_finally,
                    ctor,
                    is_reject: true,
                },
            );
            let catch_finally = JsValue::from_native_fn(r_id);
            rt.push_root(catch_finally);
            (then_finally, catch_finally)
        } else {
            (on_finally, on_finally)
        };
        rt.call_value(realm, then_method, this, &[then_finally, catch_finally])
    })();
    rt.pop_roots(root_mark);
    result
}
