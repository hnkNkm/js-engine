use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use js_vm::{
    AtomId, BufferHostHooks, HostFunction, HostHooks, HostObject, HostPropertyDescriptor, JsValue,
    ObjectId, PropKey, RealmId, Runtime, TraceSink, VmError,
};

fn make_rt() -> Runtime {
    Runtime::new(Box::new(BufferHostHooks::default()))
}

fn eval_value(rt: &mut Runtime, realm: RealmId, src: &str) -> JsValue {
    match rt.eval_script(realm, src, false) {
        Ok(value) => value,
        Err(err) => {
            let message = rt.format_error(&err);
            panic!("script should succeed: {message}\n{src}");
        }
    }
}

fn eval_string(rt: &mut Runtime, realm: RealmId, src: &str) -> String {
    let value = eval_value(rt, realm, src);
    rt.format_value(value)
}

struct RichHost {
    props: HashMap<PropKey, HostPropertyDescriptor>,
    order: Vec<PropKey>,
    proto: Option<ObjectId>,
    extensible: bool,
}

impl RichHost {
    fn new(proto: Option<ObjectId>) -> Self {
        Self {
            props: HashMap::new(),
            order: Vec::new(),
            proto,
            extensible: true,
        }
    }
}

impl HostObject for RichHost {
    fn type_name(&self) -> &str {
        "RichHost"
    }

    fn prototype(&self, _rt: &Runtime, _realm: RealmId) -> Option<ObjectId> {
        self.proto
    }

    fn own_keys(&self, rt: &mut Runtime, _realm: RealmId) -> Result<Vec<PropKey>, VmError> {
        let mut keys = self.order.clone();
        // Private atom keys must be filtered by the engine.
        keys.push(PropKey::Atom(rt.intern("\0#RichPrivate")));
        Ok(keys)
    }

    fn get_prop_key(
        &self,
        _rt: &mut Runtime,
        _realm: RealmId,
        key: PropKey,
    ) -> Result<Option<JsValue>, VmError> {
        Ok(self
            .props
            .get(&key)
            .and_then(|desc| if desc.is_accessor() { None } else { desc.value }))
    }

    fn set_prop_key(
        &mut self,
        rt: &mut Runtime,
        _realm: RealmId,
        key: PropKey,
        value: JsValue,
    ) -> Result<bool, VmError> {
        rt.write_barrier(value);
        if let PropKey::Symbol(sym) = key {
            rt.write_barrier(JsValue::from_symbol(sym));
        }
        if let Some(mut desc) = self.props.get(&key).cloned() {
            if desc.is_accessor() || !desc.writable.unwrap_or(false) {
                return Ok(false);
            }
            desc.value = Some(value);
            self.props.insert(key, desc);
            return Ok(true);
        }
        if !self.extensible {
            return Ok(false);
        }
        self.order.push(key);
        self.props.insert(key, HostPropertyDescriptor::data(value));
        Ok(true)
    }

    fn get_own_property_descriptor(
        &self,
        _rt: &mut Runtime,
        _realm: RealmId,
        key: PropKey,
    ) -> Result<Option<HostPropertyDescriptor>, VmError> {
        Ok(self.props.get(&key).cloned())
    }

    fn define_own_property(
        &mut self,
        rt: &mut Runtime,
        _realm: RealmId,
        key: PropKey,
        desc: &HostPropertyDescriptor,
    ) -> Result<bool, VmError> {
        if desc.is_accessor() && desc.is_data() {
            return Ok(false);
        }
        let existing = self.props.get(&key).cloned();
        if existing.is_none() && !self.extensible {
            return Ok(false);
        }
        if let Some(value) = desc.value {
            rt.write_barrier(value);
        }
        if let Some(value) = desc.get {
            rt.write_barrier(value);
        }
        if let Some(value) = desc.set {
            rt.write_barrier(value);
        }
        let new_desc = if let Some(cur) = existing {
            let cur_configurable = cur.configurable.unwrap_or(false);
            if !cur_configurable {
                if let Some(e) = desc.enumerable {
                    if Some(e) != cur.enumerable {
                        return Ok(false);
                    }
                }
                if desc.configurable == Some(true) {
                    return Ok(false);
                }
                if desc.is_accessor() && !cur.is_accessor() {
                    return Ok(false);
                }
                if desc.is_data() && cur.is_accessor() {
                    return Ok(false);
                }
                if cur.is_accessor() {
                    if let Some(g) = desc.get {
                        if Some(g) != cur.get {
                            return Ok(false);
                        }
                    }
                    if let Some(s) = desc.set {
                        if Some(s) != cur.set {
                            return Ok(false);
                        }
                    }
                } else {
                    if desc.writable == Some(true) && cur.writable != Some(true) {
                        return Ok(false);
                    }
                    if let Some(value) = desc.value {
                        if cur.writable == Some(false) && Some(value) != cur.value {
                            return Ok(false);
                        }
                    }
                }
            }
            let accessor = if desc.is_accessor() {
                true
            } else if desc.is_data() {
                false
            } else {
                cur.is_accessor()
            };
            let enumerable = Some(desc.enumerable.unwrap_or(cur.enumerable.unwrap_or(false)));
            let configurable = Some(
                desc.configurable
                    .unwrap_or(cur.configurable.unwrap_or(false)),
            );
            if accessor {
                HostPropertyDescriptor {
                    enumerable,
                    configurable,
                    get: Some(desc.get.or(cur.get).unwrap_or(JsValue::UNDEFINED)),
                    set: Some(desc.set.or(cur.set).unwrap_or(JsValue::UNDEFINED)),
                    ..Default::default()
                }
            } else {
                HostPropertyDescriptor {
                    enumerable,
                    configurable,
                    value: Some(desc.value.or(cur.value).unwrap_or(JsValue::UNDEFINED)),
                    writable: Some(desc.writable.unwrap_or(cur.writable.unwrap_or(false))),
                    ..Default::default()
                }
            }
        } else {
            let enumerable = Some(desc.enumerable.unwrap_or(false));
            let configurable = Some(desc.configurable.unwrap_or(false));
            if desc.is_accessor() {
                HostPropertyDescriptor {
                    enumerable,
                    configurable,
                    get: Some(desc.get.unwrap_or(JsValue::UNDEFINED)),
                    set: Some(desc.set.unwrap_or(JsValue::UNDEFINED)),
                    ..Default::default()
                }
            } else {
                HostPropertyDescriptor {
                    enumerable,
                    configurable,
                    value: Some(desc.value.unwrap_or(JsValue::UNDEFINED)),
                    writable: Some(desc.writable.unwrap_or(false)),
                    ..Default::default()
                }
            }
        };
        if !self.props.contains_key(&key) {
            self.order.push(key);
        }
        self.props.insert(key, new_desc);
        Ok(true)
    }

    fn delete_own_property(
        &mut self,
        _rt: &mut Runtime,
        _realm: RealmId,
        key: PropKey,
    ) -> Result<bool, VmError> {
        match self.props.get(&key) {
            None => Ok(true),
            Some(desc) if desc.configurable == Some(true) => {
                self.props.remove(&key);
                self.order.retain(|&k| k != key);
                Ok(true)
            }
            Some(_) => Ok(false),
        }
    }

    fn has_property(
        &self,
        _rt: &mut Runtime,
        _realm: RealmId,
        key: PropKey,
    ) -> Result<bool, VmError> {
        Ok(self.props.contains_key(&key))
    }

    fn is_extensible(&self) -> bool {
        self.extensible
    }

    fn prevent_extensions(&mut self) -> bool {
        self.extensible = false;
        true
    }

    fn trace(&self, tracer: &mut dyn TraceSink) {
        if let Some(proto) = self.proto {
            tracer.mark_object(proto);
        }
        for (key, desc) in &self.props {
            if let PropKey::Symbol(sym) = key {
                tracer.mark_symbol(*sym);
            }
            if let Some(value) = desc.value {
                tracer.mark_value(value);
            }
            if let Some(value) = desc.get {
                tracer.mark_value(value);
            }
            if let Some(value) = desc.set {
                tracer.mark_value(value);
            }
        }
    }
}

#[test]
fn host_object_properties_descriptors_enumeration_and_extensibility() {
    for stress in [false, true] {
        let mut rt = make_rt();
        rt.set_stress_gc(stress);
        let realm = rt.default_realm();
        let obj_proto = rt.realms[realm.0 as usize].object_proto;
        let proto = rt.heap.alloc_object(Some(obj_proto));
        rt.set_object_prop_str(realm, proto, "inherited", JsValue::from_int32(5));
        rt.set_global_str(realm, "proto", JsValue::from_object(proto));

        let host = rt.alloc_host_object(RichHost::new(Some(proto)));
        rt.set_global_str(realm, "h", host);

        let out = eval_string(
            &mut rt,
            realm,
            r#"
            h.name = "demo";
            h[0] = "zero";
            h[1] = "one";
            Object.defineProperty(h, "hidden", {
                value: 99, writable: true, enumerable: false, configurable: true,
            });
            let backing = "init";
            Object.defineProperty(h, "acc", {
                get() { return "ACC:" + this.name; },
                set(v) { backing = v; this.name = v; },
                enumerable: true,
                configurable: true,
            });
            const sym = Symbol("s");
            h[sym] = "symval";
            globalThis.sym = sym;
            const keys = Object.keys(h).join(",");
            const values = Object.values(h).join(",");
            const entries = Object.entries(h).map(([k, v]) => k + ":" + v).join(",");
            const names = Object.getOwnPropertyNames(h).join(",");
            const syms = Object.getOwnPropertySymbols(h);
            const hiddenDesc = Object.getOwnPropertyDescriptor(h, "hidden");
            const descriptors = Object.getOwnPropertyDescriptors(h);
            const descNames = Object.getOwnPropertyNames(descriptors).join(",");
            const descSyms = Object.getOwnPropertySymbols(descriptors).length;
            const assigned = Object.assign({}, h);
            const assignedKeys = Object.keys(assigned).join(",");
            const assignedSym = assigned[sym];
            const spread = { ...h };
            const spreadKeys = Object.keys(spread).join(",");
            const spreadSym = spread[sym];
            const json = JSON.stringify(h);
            const inKeys = [];
            for (const k in h) inKeys.push(k);
            const forIn = inKeys.join(",");
            h.acc = "changed";
            const accUpdated = h.acc + ":" + backing;
            h[sym] = "sym2";
            const symUpdated = h[sym];
            [
                keys,
                values,
                entries,
                names,
                syms.length === 1 && syms[0] === sym,
                hiddenDesc.value === 99 && hiddenDesc.enumerable === false,
                hiddenDesc.writable === true && hiddenDesc.configurable === true,
                descNames,
                descSyms,
                descriptors.hidden.enumerable === false,
                assignedKeys,
                assignedSym,
                spreadKeys,
                spreadSym,
                json,
                forIn,
                h[0],
                h["1"],
                h.inherited,
                "inherited" in h,
                Object.getPrototypeOf(h) === proto,
                Object.keys(h).includes("inherited") === false,
                accUpdated,
                symUpdated,
            ].join("|");
            "#,
        );
        let expected = [
            "name,0,1,acc",
            "demo,zero,one,ACC:demo",
            "name:demo,0:zero,1:one,acc:ACC:demo",
            "name,0,1,hidden,acc",
            "true",
            "true",
            "true",
            "name,0,1,hidden,acc",
            "1",
            "true",
            "name,0,1,acc",
            "symval",
            "name,0,1,acc",
            "symval",
            r#"{"name":"demo","0":"zero","1":"one","acc":"ACC:demo"}"#,
            "name,0,1,acc,inherited",
            "zero",
            "one",
            "5",
            "true",
            "true",
            "true",
            "ACC:changed:changed",
            "sym2",
        ]
        .join("|");
        assert_eq!(out, expected, "stress={stress}");

        // Descriptor definition, deletion, has, and extensibility transitions.
        let ops = eval_string(
            &mut rt,
            realm,
            r#"
            const checks = [];
            Object.defineProperty(h, "newProp", {
                value: 42, writable: true, enumerable: true, configurable: true,
            });
            checks.push(h.newProp === 42);
            checks.push(Object.hasOwn(h, "newProp"));
            checks.push(Object.prototype.hasOwnProperty.call(h, "name"));
            checks.push(Reflect.has(h, "name"));
            checks.push("name" in h);
            const ref = Reflect.defineProperty(h, "refProp", { value: 7 });
            const refDesc = Object.getOwnPropertyDescriptor(h, "refProp");
            checks.push(ref === true);
            checks.push(refDesc.value === 7 && refDesc.writable === false);
            checks.push(refDesc.enumerable === false && refDesc.configurable === false);
            checks.push(Reflect.deleteProperty(h, "refProp") === false);
            let strictDeleteFailed = false;
            try {
                (function () { "use strict"; delete h.refProp; })();
            } catch (e) {
                strictDeleteFailed = e instanceof TypeError;
            }
            checks.push(strictDeleteFailed);
            checks.push(delete h.newProp === true);
            checks.push(h.newProp === undefined);
            checks.push(delete h.refProp === false);
            Object.defineProperties(h, {
                dp1: { value: 1, writable: true, enumerable: true, configurable: true },
                dp2: { value: 2, enumerable: false, configurable: true },
            });
            checks.push(h.dp1 === 1 && h.dp2 === 2);
            checks.push(Reflect.getOwnPropertyDescriptor(h, "hidden").value === 99);
            checks.push(Reflect.ownKeys(h).includes("name"));
            checks.push(Object.isExtensible(h) === true);
            checks.push(Object.preventExtensions(h) === h);
            checks.push(Object.isExtensible(h) === false);
            checks.push(Reflect.isExtensible(h) === false);
            h.extra = 1;
            checks.push(h.extra === undefined);
            let strictAssignFailed = false;
            try {
                (function () { "use strict"; h.extra2 = 1; })();
            } catch (e) {
                strictAssignFailed = e instanceof TypeError;
            }
            checks.push(strictAssignFailed);
            let defineFailed = false;
            try {
                Object.defineProperty(h, "extra3", { value: 1 });
            } catch (e) {
                defineFailed = e instanceof TypeError;
            }
            checks.push(defineFailed);
            checks.push(Reflect.defineProperty(h, "extra4", { value: 1 }) === false);
            checks.push(Reflect.preventExtensions(h) === true);
            checks.join(",");
            "#,
        );
        assert_eq!(ops, vec!["true"; 25].join(","), "stress={stress}");

        // Symbol-keyed host values and JS closures stored by the host survive GC.
        rt.collect_garbage();
        let after_gc = eval_string(
            &mut rt,
            realm,
            r#"
            const s = Object.getOwnPropertySymbols(h)[0];
            [h[s], h.acc, Object.getOwnPropertyDescriptor(h, "hidden").value].join("|");
            "#,
        );
        assert_eq!(after_gc, "sym2|ACC:changed|99", "stress={stress}");
    }
}

struct CallableHost {
    count: i32,
    state: JsValue,
    last_this: JsValue,
    last_new_target: JsValue,
    proto: Option<ObjectId>,
    ctor_proto: Option<ObjectId>,
    constructible: bool,
}

impl CallableHost {
    fn new(proto: Option<ObjectId>, ctor_proto: Option<ObjectId>, constructible: bool) -> Self {
        Self {
            count: 0,
            state: JsValue::UNDEFINED,
            last_this: JsValue::UNDEFINED,
            last_new_target: JsValue::UNDEFINED,
            proto,
            ctor_proto,
            constructible,
        }
    }
}

impl HostObject for CallableHost {
    fn type_name(&self) -> &str {
        "CallableHost"
    }

    fn prototype(&self, _rt: &Runtime, _realm: RealmId) -> Option<ObjectId> {
        self.proto
    }

    fn get_prop_key(
        &self,
        rt: &mut Runtime,
        _realm: RealmId,
        key: PropKey,
    ) -> Result<Option<JsValue>, VmError> {
        if key == PropKey::Atom(AtomId::PROTOTYPE) {
            return Ok(self.ctor_proto.map(JsValue::from_object));
        }
        match key {
            PropKey::Atom(atom) => match rt.atoms.get(atom) {
                "count" => Ok(Some(JsValue::from_int32(self.count))),
                "lastThis" => Ok(Some(self.last_this)),
                "lastNewTarget" => Ok(Some(self.last_new_target)),
                "state" => Ok(Some(self.state)),
                _ => Ok(None),
            },
            PropKey::Symbol(_) => Ok(None),
        }
    }

    fn own_keys(&self, rt: &mut Runtime, _realm: RealmId) -> Result<Vec<PropKey>, VmError> {
        let mut keys = vec![
            PropKey::Atom(rt.intern("count")),
            PropKey::Atom(rt.intern("lastThis")),
            PropKey::Atom(rt.intern("lastNewTarget")),
            PropKey::Atom(rt.intern("state")),
        ];
        if self.ctor_proto.is_some() {
            keys.push(PropKey::Atom(AtomId::PROTOTYPE));
        }
        Ok(keys)
    }

    fn get_own_property_descriptor(
        &self,
        rt: &mut Runtime,
        realm: RealmId,
        key: PropKey,
    ) -> Result<Option<HostPropertyDescriptor>, VmError> {
        if key == PropKey::Atom(AtomId::PROTOTYPE) {
            if let Some(proto) = self.ctor_proto {
                return Ok(Some(
                    HostPropertyDescriptor::data(JsValue::from_object(proto))
                        .writable(true)
                        .enumerable(false)
                        .configurable(false),
                ));
            }
        }
        Ok(self
            .get_prop_key(rt, realm, key)?
            .map(HostPropertyDescriptor::data))
    }

    fn set_prop_key(
        &mut self,
        rt: &mut Runtime,
        _realm: RealmId,
        key: PropKey,
        value: JsValue,
    ) -> Result<bool, VmError> {
        if key == PropKey::Atom(AtomId::PROTOTYPE) || key == PropKey::Atom(rt.intern("count")) {
            return Ok(false);
        }
        if key == PropKey::Atom(rt.intern("state")) {
            rt.write_barrier(value);
            self.state = value;
            return Ok(true);
        }
        Ok(false)
    }

    fn is_callable(&self) -> bool {
        true
    }

    fn call(
        &mut self,
        rt: &mut Runtime,
        _realm: RealmId,
        this: JsValue,
        _args: &[JsValue],
    ) -> Result<JsValue, VmError> {
        self.count += 1;
        rt.write_barrier(this);
        self.last_this = this;
        Ok(JsValue::from_int32(self.count))
    }

    fn is_constructor(&self) -> bool {
        self.constructible
    }

    fn construct(
        &mut self,
        rt: &mut Runtime,
        _realm: RealmId,
        args: &[JsValue],
        new_target: JsValue,
    ) -> Result<JsValue, VmError> {
        if !self.constructible {
            return Err(VmError::TypeError(
                "CallableHost is not a constructor".into(),
            ));
        }
        rt.write_barrier(new_target);
        self.last_new_target = new_target;
        let obj = rt.heap.alloc_object(self.ctor_proto);
        let obj_val = JsValue::from_object(obj);
        if let Some(&arg) = args.first() {
            rt.write_barrier(arg);
            let arg_atom = rt.intern("arg");
            rt.heap.set_own_property(obj, arg_atom, arg);
        }
        if let Some(proto) = self.ctor_proto {
            rt.heap.write_barrier(JsValue::from_object(proto));
        }
        let _ = obj_val;
        Ok(JsValue::from_object(obj))
    }

    fn trace(&self, tracer: &mut dyn TraceSink) {
        if let Some(proto) = self.proto {
            tracer.mark_object(proto);
        }
        if let Some(proto) = self.ctor_proto {
            tracer.mark_object(proto);
        }
        tracer.mark_value(self.state);
        tracer.mark_value(self.last_this);
        tracer.mark_value(self.last_new_target);
    }
}

struct HostFnState {
    value: JsValue,
}

#[test]
fn callable_and_constructable_host_objects_and_host_function_state() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    let ctor_proto = rt.heap.alloc_object(Some(obj_proto));

    let callable = rt.alloc_host_object(CallableHost::new(None, Some(ctor_proto), true));
    rt.set_global_str(realm, "fn", callable);

    let out = eval_string(
        &mut rt,
        realm,
        r#"
        (() => {
        const f = fn;
        const checks = [];
        checks.push(typeof f === "function");
        checks.push(f() === 1);
        checks.push(f() === 2);
        checks.push(f instanceof Function);
        checks.push(Object.getPrototypeOf(f) === Function.prototype);
        checks.push(f.call("T") === 3);
        checks.push(f.lastThis === "T");
        checks.push(f.apply(null, [1, 2]) === 4);
        checks.push(f.lastThis === null);
        const b = f.bind("B");
        checks.push(typeof b === "function");
        checks.push(b() === 5);
        checks.push(f.lastThis === "B");
        const obj = new f(41);
        checks.push(obj.arg === 41);
        checks.push(obj instanceof f);
        checks.push(Object.getPrototypeOf(obj) === f.prototype);
        checks.push(f.lastNewTarget === f);
        const robj = Reflect.construct(f, [42]);
        checks.push(robj.arg === 42 && robj instanceof f);
        const bobj = new b(43);
        checks.push(bobj.arg === 43 && bobj instanceof f);
        checks.push(Function.prototype.toString.call(f).includes("native code"));
        checks.push(Object.getOwnPropertyDescriptor(f, "prototype").enumerable === false);
        checks.push(Object.getOwnPropertyNames(f).includes("prototype"));
        checks.push(f.count === 5);
        return checks.join(",");
        })();
        "#,
    );
    assert_eq!(
        out,
        [
            "true", "true", "true", "true", "true", "true", "true", "true", "true", "true", "true",
            "true", "true", "true", "true", "true", "true", "true", "true", "true", "true", "true",
        ]
        .join(",")
    );

    let state = Rc::new(RefCell::new(HostFnState {
        value: JsValue::UNDEFINED,
    }));
    let state_cb = Rc::clone(&state);
    let state_trace = Rc::clone(&state);
    let host_fn = HostFunction::new("stateful", move |rt, _realm, _this, args| {
        if args.is_empty() {
            return Ok(state_cb.borrow().value);
        }
        let value = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        rt.write_barrier(value);
        state_cb.borrow_mut().value = value;
        Ok(value)
    })
    .with_trace(move |sink| {
        sink.mark_value(state_trace.borrow().value);
    });
    let host_fn_val = rt.alloc_host_object(host_fn);
    rt.set_global_str(realm, "save", host_fn_val);

    let stateful = eval_string(
        &mut rt,
        realm,
        r#"
        (() => {
        const checks = [];
        checks.push(typeof save === "function");
        checks.push(save({ hello: "world" }).hello === "world");
        checks.push(save().hello === "world");
        checks.push(save.call(null, { x: 9 }).x === 9);
        checks.push(save.apply(null, [{ y: 10 }]).y === 10);
        const bound = save.bind(null);
        checks.push(typeof bound === "function");
        checks.push(bound({ z: 11 }).z === 11);
        checks.push(save().z === 11);
        checks.push(save instanceof Function);
        checks.push(Function.prototype.toString.call(save).includes("native code"));
        return checks.join(",");
        })();
        "#,
    );
    assert_eq!(
        stateful,
        "true,true,true,true,true,true,true,true,true,true"
    );

    // The captured value lives only in the host function state, not in JS.
    eval_value(&mut rt, realm, "save({ hello: 'gc', nested: [1, 2, 3] });");
    for _ in 0..16 {
        eval_value(
            &mut rt,
            realm,
            "for (let i = 0; i < 8; i++) { const garbage = { i, arr: [i, i + 1] }; }",
        );
    }
    rt.collect_garbage();
    let mut finished = false;
    for _ in 0..100_000 {
        if rt.gc_step(4) {
            finished = true;
            break;
        }
    }
    assert!(finished, "incremental GC did not complete");
    assert_eq!(
        eval_string(
            &mut rt,
            realm,
            "const v = save(); v.hello === 'gc' && v.nested[2] === 3"
        ),
        "true"
    );

    // HostFunction with constructor support and own `prototype` property.
    let hf_ctor_proto = rt.heap.alloc_object(Some(obj_proto));
    let ctor_fn = HostFunction::new("HostCtor", move |_rt, _realm, _this, _args| {
        Ok(JsValue::from_int32(7))
    })
    .with_constructor(move |rt, _realm, args, _new_target| {
        let obj = rt.heap.alloc_object(Some(hf_ctor_proto));
        if let Some(&arg) = args.first() {
            rt.write_barrier(arg);
            let atom = rt.intern("arg");
            rt.heap.set_own_property(obj, atom, arg);
        }
        Ok(JsValue::from_object(obj))
    })
    .with_constructor_prototype(hf_ctor_proto);
    let ctor_fn_val = rt.alloc_host_object(ctor_fn);
    rt.set_global_str(realm, "HostCtor", ctor_fn_val);
    let ctor_out = eval_string(
        &mut rt,
        realm,
        r#"
        (() => {
        const checks = [];
        checks.push(typeof HostCtor === "function");
        checks.push(HostCtor() === 7);
        const obj = new HostCtor(8);
        checks.push(obj.arg === 8);
        checks.push(obj instanceof HostCtor);
        checks.push(Object.getPrototypeOf(obj) === HostCtor.prototype);
        const desc = Object.getOwnPropertyDescriptor(HostCtor, "prototype");
        checks.push(desc.enumerable === false && desc.writable === true);
        checks.push(Object.getOwnPropertyNames(HostCtor).includes("prototype"));
        const Bound = HostCtor.bind(null);
        const boundObj = new Bound(9);
        checks.push(boundObj.arg === 9 && boundObj instanceof HostCtor);
        return checks.join(",");
        })();
        "#,
    );
    assert_eq!(ctor_out, "true,true,true,true,true,true,true,true");
}

#[test]
fn per_realm_microtask_isolation_and_realm_destruction() {
    let mut rt = make_rt();
    let realm0 = rt.default_realm();
    let realm1 = rt.create_realm();
    let script0 = r#"
        globalThis.log = [];
        queueMicrotask(() => log.push("m0"));
        Promise.resolve(1).then((v) => log.push("p" + v));
        (async () => { await Promise.resolve(2); log.push("a2"); })();
    "#;
    let script1 = r#"
        globalThis.log = [];
        queueMicrotask(() => log.push("b-m0"));
        Promise.resolve(10).then((v) => log.push("b-p" + v));
        (async () => { await Promise.resolve(20); log.push("b-a20"); })();
    "#;
    rt.eval_script(realm0, script0, false)
        .expect("realm0 script");
    rt.eval_script(realm1, script1, false)
        .expect("realm1 script");

    assert!(rt.has_pending_microtasks());
    assert!(rt.has_pending_microtasks_for(realm0));
    assert!(rt.has_pending_microtasks_for(realm1));

    // A callable host microtask records which realm executed it.
    let seen_realm = Rc::new(RefCell::new(None));
    let seen_cb = Rc::clone(&seen_realm);
    let realm_cb = HostFunction::new("realmProbe", move |_rt, realm, _this, _args| {
        *seen_cb.borrow_mut() = Some(realm);
        Ok(JsValue::UNDEFINED)
    });
    let realm_cb_val = rt.alloc_host_object(realm_cb);
    rt.set_global_str(realm1, "realmProbe", realm_cb_val);
    rt.eval_script(realm1, "queueMicrotask(realmProbe);", false)
        .expect("schedule host microtask");
    assert!(rt.has_pending_microtasks_for(realm1));

    let drained0 = rt.drain_microtasks(realm0).expect("drain realm0");
    assert!(drained0 >= 3, "expected realm0 jobs, got {drained0}");
    assert_eq!(eval_string(&mut rt, realm0, "log.join(',')"), "m0,p1,a2");
    assert_eq!(eval_string(&mut rt, realm1, "log.length"), "0");
    assert!(!rt.has_pending_microtasks_for(realm0));
    assert!(rt.has_pending_microtasks_for(realm1));
    assert!(seen_realm.borrow().is_none());
    assert!(rt.has_pending_microtasks());

    let drained1 = rt.drain_microtasks(realm1).expect("drain realm1");
    assert!(drained1 >= 4, "expected realm1 jobs, got {drained1}");
    assert_eq!(
        eval_string(&mut rt, realm1, "log.join(',')"),
        "b-m0,b-p10,b-a20"
    );
    assert_eq!(seen_realm.borrow().as_ref(), Some(&realm1));
    assert!(!rt.has_pending_microtasks());
    assert!(!rt.has_pending_microtasks_for(realm1));

    // Destroying a realm drops its queued microtasks and its slot is reusable
    // without leaking old jobs into the new realm.
    let doomed = rt.create_realm();
    rt.eval_script(
        doomed,
        "globalThis.ran = 0; queueMicrotask(() => { ran = 1; });",
        false,
    )
    .expect("doomed script");
    assert!(rt.has_pending_microtasks_for(doomed));
    assert!(rt.destroy_realm(doomed));
    assert!(!rt.has_pending_microtasks_for(doomed));
    assert!(rt.drain_microtasks(doomed).is_err());

    let reused = rt.create_realm();
    assert_eq!(reused, doomed);
    rt.eval_script(reused, "globalThis.ran = 0;", false)
        .expect("reused script");
    assert_eq!(rt.drain_microtasks(reused).expect("drain reused"), 0);
    assert_eq!(eval_string(&mut rt, reused, "String(ran)"), "0");
}

#[derive(Clone)]
struct RejectionEvent {
    realm: RealmId,
    promise: JsValue,
    reason: JsValue,
    handled: bool,
}

#[derive(Clone)]
struct ScheduledTask {
    realm: RealmId,
    id: u64,
    callback: JsValue,
}

#[derive(Default)]
struct HookLog {
    rejections: Vec<RejectionEvent>,
    scheduled: Vec<ScheduledTask>,
    cancelled: Vec<(RealmId, u64)>,
    next_id: u64,
}

struct RecordingHooks {
    log: Rc<RefCell<HookLog>>,
}

impl HostHooks for RecordingHooks {
    fn console_log(&mut self, _line: &str) {}
    fn now_millis(&self) -> f64 {
        0.0
    }

    fn on_unhandled_rejection(
        &mut self,
        realm: RealmId,
        promise: JsValue,
        reason: JsValue,
        handled: bool,
    ) {
        self.log.borrow_mut().rejections.push(RejectionEvent {
            realm,
            promise,
            reason,
            handled,
        });
    }

    fn schedule_task(&mut self, realm: RealmId, callback: JsValue) -> Result<u64, VmError> {
        let mut log = self.log.borrow_mut();
        log.next_id += 1;
        let id = log.next_id;
        log.scheduled.push(ScheduledTask {
            realm,
            id,
            callback,
        });
        Ok(id)
    }

    fn cancel_task(&mut self, realm: RealmId, id: u64) -> bool {
        let mut log = self.log.borrow_mut();
        log.cancelled.push((realm, id));
        true
    }
}

#[test]
fn unhandled_rejection_and_task_scheduler_hooks() {
    let log = Rc::new(RefCell::new(HookLog::default()));
    let mut rt = Runtime::new(Box::new(RecordingHooks {
        log: Rc::clone(&log),
    }));
    let realm0 = rt.default_realm();
    let realm1 = rt.create_realm();

    eval_value(
        &mut rt,
        realm0,
        "globalThis.p = Promise.reject('boom'); p.catch(() => {});",
    );
    eval_value(
        &mut rt,
        realm1,
        "globalThis.p = Promise.reject('unhandled');",
    );

    let events = log.borrow().rejections.clone();
    assert_eq!(events.len(), 3, "events: {}", events.len());
    assert_eq!(events[0].realm, realm0);
    assert!(!events[0].handled);
    assert_eq!(rt.format_value(events[0].reason), "boom");
    assert_eq!(events[1].realm, realm0);
    assert!(events[1].handled);
    assert_eq!(rt.format_value(events[1].reason), "boom");
    assert_eq!(events[2].realm, realm1);
    assert!(!events[2].handled);
    assert_eq!(rt.format_value(events[2].reason), "unhandled");
    let p0 = rt.get_global_str(realm0, "p");
    let p1 = rt.get_global_str(realm1, "p");
    assert_eq!(events[0].promise, p0);
    assert_eq!(events[1].promise, p0);
    assert_eq!(events[2].promise, p1);

    // Existing JS rejection tracker still runs alongside the host hook.
    let tracker = eval_value(
        &mut rt,
        realm0,
        "globalThis.trackerEvents = []; (p, r, h) => trackerEvents.push(String(r) + ':' + h);",
    );
    rt.set_promise_rejection_tracker(realm0, tracker);
    eval_value(
        &mut rt,
        realm0,
        "const q = Promise.reject('tracked'); q.catch(() => {});",
    );
    assert_eq!(
        eval_string(&mut rt, realm0, "trackerEvents.join(',')"),
        "tracked:false,tracked:true"
    );
    let count = log.borrow().rejections.len();
    assert_eq!(count, 5);
    assert_eq!(
        rt.format_value(log.borrow().rejections[3].reason),
        "tracked"
    );
    assert!(!log.borrow().rejections[3].handled);
    assert!(log.borrow().rejections[4].handled);

    // JS-facing setTimeout/clearTimeout delegate to the host scheduler hooks.
    eval_value(
        &mut rt,
        realm0,
        r#"
        globalThis.ran = 0;
        globalThis.timerId = setTimeout(() => { ran = 1; }, 5);
        clearTimeout(timerId);
        "#,
    );
    let scheduled = log.borrow().scheduled.clone();
    assert_eq!(scheduled.len(), 1);
    assert_eq!(scheduled[0].realm, realm0);
    let timer_id = scheduled[0].id;
    assert!(log
        .borrow()
        .cancelled
        .iter()
        .any(|&(realm, id)| realm == realm0 && id == timer_id));
    assert_eq!(eval_string(&mut rt, realm0, "String(ran)"), "0");

    // Scheduling a task roots the callback (and its captured values) in GC,
    // even when the host keeps no GC-visible root of its own.
    eval_value(
        &mut rt,
        realm0,
        r#"
        globalThis.ran = 0;
        setTimeout((() => {
            const secret = { value: 77 };
            return () => { ran = secret.value; };
        })(), 0);
        "#,
    );
    let task = log
        .borrow()
        .scheduled
        .iter()
        .rev()
        .find(|task| task.realm == realm0)
        .cloned()
        .expect("scheduled task");
    rt.collect_garbage();
    let mut finished = false;
    for _ in 0..100_000 {
        if rt.gc_step(4) {
            finished = true;
            break;
        }
    }
    assert!(finished, "incremental GC did not finish");
    rt.call_value(realm0, task.callback, JsValue::UNDEFINED, &[])
        .expect("scheduled callback should still be alive");
    assert_eq!(eval_string(&mut rt, realm0, "String(ran)"), "77");
    assert!(rt.cancel_task(realm0, task.id));
    assert!(log
        .borrow()
        .cancelled
        .iter()
        .any(|&(realm, id)| realm == realm0 && id == task.id));

    // Non-callable task callbacks are rejected.
    assert!(matches!(
        rt.schedule_task(realm0, JsValue::from_int32(1)),
        Err(VmError::TypeError(_))
    ));

    // Destroying a realm cancels its scheduled tasks through the hook.
    let realm2 = rt.create_realm();
    eval_value(&mut rt, realm2, "setTimeout(() => {}, 0);");
    let doomed_task = log
        .borrow()
        .scheduled
        .iter()
        .find(|task| task.realm == realm2)
        .cloned()
        .expect("realm2 task");
    assert!(rt.destroy_realm(realm2));
    assert!(log
        .borrow()
        .cancelled
        .iter()
        .any(|&(realm, id)| realm == realm2 && id == doomed_task.id));

    // Default host hooks report that no task scheduler is configured.
    let mut default_rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let default_realm = default_rt.default_realm();
    assert!(default_rt
        .eval_script(default_realm, "setTimeout(() => {}, 0);", false)
        .is_err());
}

#[test]
fn host_objects_and_callbacks_survive_stress_gc() {
    let mut rt = make_rt();
    rt.set_stress_gc(true);
    let realm = rt.default_realm();
    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    let proto = rt.heap.alloc_object(Some(obj_proto));
    let host = rt.alloc_host_object(RichHost::new(Some(proto)));
    rt.set_global_str(realm, "h", host);

    let state = Rc::new(RefCell::new(HostFnState {
        value: JsValue::UNDEFINED,
    }));
    let state_cb = Rc::clone(&state);
    let state_trace = Rc::clone(&state);
    let host_fn = HostFunction::new("save", move |rt, _realm, _this, args| {
        if args.is_empty() {
            return Ok(state_cb.borrow().value);
        }
        let value = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        rt.write_barrier(value);
        state_cb.borrow_mut().value = value;
        Ok(value)
    })
    .with_trace(move |sink| {
        sink.mark_value(state_trace.borrow().value);
    });
    let host_fn_val = rt.alloc_host_object(host_fn);
    rt.set_global_str(realm, "save", host_fn_val);

    let out = eval_string(
        &mut rt,
        realm,
        r#"
        h.value = "v";
        const s = Symbol("stress");
        h[s] = { n: 3 };
        save({ n: 9 });
        globalThis.keep = s;
        let total = 0;
        for (let i = 0; i < 10; i++) {
            const a = { i, n: i + 1 };
            h["k" + i] = a;
            save(a);
            total += h.value.length;
        }
        const hs = h[s];
        const sv = save();
        [
            total,
            typeof hs,
            hs && hs.n,
            typeof sv,
            sv && sv.n,
            Object.keys(h).join(","),
            Object.getOwnPropertySymbols(h).length,
            typeof save === "function",
        ].join("|");
        "#,
    );
    assert_eq!(
        out,
        "10|object|3|object|10|value,k0,k1,k2,k3,k4,k5,k6,k7,k8,k9|1|true"
    );
}
