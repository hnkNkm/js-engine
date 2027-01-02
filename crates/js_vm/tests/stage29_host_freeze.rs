use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use js_vm::{
    BufferHostHooks, HostFunction, HostObject, HostPropertyDescriptor, JsValue, PropKey, RealmId,
    Runtime, TraceSink, VmError,
};

fn make_rt(stress_gc: bool) -> Runtime {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    rt.set_stress_gc(stress_gc);
    rt
}

fn eval_string(rt: &mut Runtime, realm: RealmId, src: &str) -> String {
    let val = rt
        .eval_script(realm, src, false)
        .unwrap_or_else(|e| panic!("eval failed: {} for {src}", rt.format_error(&e)));
    rt.format_value(val)
}

struct HostProps {
    order: Vec<PropKey>,
    props: HashMap<PropKey, HostPropertyDescriptor>,
    extensible: bool,
}

impl HostProps {
    fn new() -> Self {
        Self {
            order: Vec::new(),
            props: HashMap::new(),
            extensible: true,
        }
    }

    fn insert(&mut self, key: PropKey, desc: HostPropertyDescriptor) {
        if !self.props.contains_key(&key) {
            self.order.push(key);
        }
        self.props.insert(key, desc);
    }
}

impl HostObject for HostProps {
    fn type_name(&self) -> &str {
        "HostProps"
    }

    fn own_keys(&self, _rt: &mut Runtime, _realm: RealmId) -> Result<Vec<PropKey>, VmError> {
        Ok(self.order.clone())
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
        if let Some(mut desc) = self.props.get(&key).cloned() {
            if desc.is_accessor() || desc.writable != Some(true) {
                return Ok(false);
            }
            rt.write_barrier(value);
            desc.value = Some(value);
            self.props.insert(key, desc);
            return Ok(true);
        }
        if !self.extensible {
            return Ok(false);
        }
        rt.write_barrier(value);
        self.insert(key, HostPropertyDescriptor::data(value));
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
        if let Some(cur) = &existing {
            if cur.configurable != Some(true) {
                if desc.configurable == Some(true) {
                    return Ok(false);
                }
                if let Some(enumerable) = desc.enumerable {
                    if Some(enumerable) != cur.enumerable {
                        return Ok(false);
                    }
                }
                if desc.is_accessor() && !cur.is_accessor() {
                    return Ok(false);
                }
                if desc.is_data() && cur.is_accessor() {
                    return Ok(false);
                }
                if cur.is_accessor() {
                    if let Some(get) = desc.get {
                        if Some(get) != cur.get {
                            return Ok(false);
                        }
                    }
                    if let Some(set) = desc.set {
                        if Some(set) != cur.set {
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
        }
        let new_desc = if desc.is_accessor() {
            let cur = existing.as_ref();
            HostPropertyDescriptor {
                enumerable: Some(
                    desc.enumerable
                        .unwrap_or(cur.and_then(|c| c.enumerable).unwrap_or(false)),
                ),
                configurable: Some(
                    desc.configurable
                        .unwrap_or(cur.and_then(|c| c.configurable).unwrap_or(false)),
                ),
                get: Some(
                    desc.get
                        .or(cur.and_then(|c| c.get))
                        .unwrap_or(JsValue::UNDEFINED),
                ),
                set: Some(
                    desc.set
                        .or(cur.and_then(|c| c.set))
                        .unwrap_or(JsValue::UNDEFINED),
                ),
                ..HostPropertyDescriptor::default()
            }
        } else {
            let cur = existing.as_ref();
            HostPropertyDescriptor {
                enumerable: Some(
                    desc.enumerable
                        .unwrap_or(cur.and_then(|c| c.enumerable).unwrap_or(false)),
                ),
                configurable: Some(
                    desc.configurable
                        .unwrap_or(cur.and_then(|c| c.configurable).unwrap_or(false)),
                ),
                value: Some(
                    desc.value
                        .or(cur.and_then(|c| c.value))
                        .unwrap_or(JsValue::UNDEFINED),
                ),
                writable: Some(
                    desc.writable
                        .unwrap_or(cur.and_then(|c| c.writable).unwrap_or(false)),
                ),
                ..HostPropertyDescriptor::default()
            }
        };
        if let Some(value) = new_desc.value {
            rt.write_barrier(value);
        }
        self.insert(key, new_desc);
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

    fn is_extensible(&self) -> bool {
        self.extensible
    }

    fn prevent_extensions(&mut self) -> bool {
        self.extensible = false;
        true
    }

    fn trace(&self, tracer: &mut dyn TraceSink) {
        for desc in self.props.values() {
            if let Some(value) = desc.value {
                tracer.mark_value(value);
            }
        }
    }
}

fn setup_host(rt: &mut Runtime, realm: RealmId, stress: bool) -> Rc<RefCell<HostProps>> {
    let state = Rc::new(RefCell::new(HostProps::new()));
    struct SharedHost(Rc<RefCell<HostProps>>);
    impl HostObject for SharedHost {
        fn type_name(&self) -> &str {
            "SharedHost"
        }
        fn own_keys(&self, rt: &mut Runtime, realm: RealmId) -> Result<Vec<PropKey>, VmError> {
            self.0.borrow().own_keys(rt, realm)
        }
        fn get_prop_key(
            &self,
            rt: &mut Runtime,
            realm: RealmId,
            key: PropKey,
        ) -> Result<Option<JsValue>, VmError> {
            self.0.borrow().get_prop_key(rt, realm, key)
        }
        fn set_prop_key(
            &mut self,
            rt: &mut Runtime,
            realm: RealmId,
            key: PropKey,
            value: JsValue,
        ) -> Result<bool, VmError> {
            self.0.borrow_mut().set_prop_key(rt, realm, key, value)
        }
        fn get_own_property_descriptor(
            &self,
            rt: &mut Runtime,
            realm: RealmId,
            key: PropKey,
        ) -> Result<Option<HostPropertyDescriptor>, VmError> {
            self.0.borrow().get_own_property_descriptor(rt, realm, key)
        }
        fn define_own_property(
            &mut self,
            rt: &mut Runtime,
            realm: RealmId,
            key: PropKey,
            desc: &HostPropertyDescriptor,
        ) -> Result<bool, VmError> {
            self.0
                .borrow_mut()
                .define_own_property(rt, realm, key, desc)
        }
        fn delete_own_property(
            &mut self,
            rt: &mut Runtime,
            realm: RealmId,
            key: PropKey,
        ) -> Result<bool, VmError> {
            self.0.borrow_mut().delete_own_property(rt, realm, key)
        }
        fn is_extensible(&self) -> bool {
            self.0.borrow().is_extensible()
        }
        fn prevent_extensions(&mut self) -> bool {
            self.0.borrow_mut().prevent_extensions()
        }
        fn trace(&self, tracer: &mut dyn TraceSink) {
            self.0.borrow().trace(tracer)
        }
    }
    let shared = SharedHost(Rc::clone(&state));
    let value = rt.alloc_host_object(shared);
    rt.set_global_str(realm, "h", value);
    let _ = stress;
    state
}

#[test]
fn host_object_freeze_and_seal_default_hooks() {
    for stress in [false, true] {
        let mut rt = make_rt(stress);
        let realm = rt.default_realm();
        let _state = setup_host(&mut rt, realm, stress);
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            const sym = Symbol("s");
            h.a = 1;
            h.b = 2;
            h[sym] = 3;
            Object.defineProperty(h, "hidden", { value: 4, writable: true, enumerable: false, configurable: true });
            const throwsType = (fn) => { try { fn(); return false; } catch (e) { return e instanceof TypeError; } };

            out.push("init=" + [Object.isExtensible(h), Object.isSealed(h), Object.isFrozen(h)].join(":"));

            const sealed = Object.seal(h);
            const sd = Object.getOwnPropertyDescriptor(h, "a");
            const hidden = Object.getOwnPropertyDescriptor(h, "hidden");
            out.push("seal=" + [sealed === h, Object.isExtensible(h), Object.isSealed(h), Object.isFrozen(h), sd.writable, sd.enumerable, sd.configurable, hidden.writable, hidden.enumerable, hidden.configurable].join(":"));

            h.a = 10;
            out.push("sealWrite=" + h.a + ":" + throwsType(() => { "use strict"; delete h.a; }) + ":" + throwsType(() => { "use strict"; h.c = 3; }));

            const f = Object.freeze(h);
            const fd = Object.getOwnPropertyDescriptor(h, "a");
            const fs = Object.getOwnPropertyDescriptor(h, sym);
            out.push("freeze=" + [f === h, Object.isExtensible(h), Object.isSealed(h), Object.isFrozen(h), fd.writable, fd.configurable, fs.writable, fs.configurable].join(":"));

            out.push("frozenWrite=" + throwsType(() => { "use strict"; h.a = 99; }) + ":" + throwsType(() => { "use strict"; delete h.b; }) + ":" + h.a);
            out.push("frozenDefine=" + Reflect.defineProperty(h, "a", { value: 99 }) + ":" + Reflect.defineProperty(h, "a", { writable: true }) + ":" + Reflect.defineProperty(h, "a", { configurable: true }));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            [
                "init=true:false:false",
                "seal=true:false:true:false:true:true:false:true:false:false",
                "sealWrite=10:true:true",
                "freeze=true:false:true:true:false:false:false:false",
                "frozenWrite=true:true:10",
                "frozenDefine=false:false:false",
            ]
            .join("|"),
            "stress={stress}"
        );
    }
}

#[test]
fn host_function_freeze_seal_and_constructor_prototype() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    let ctor_proto = rt.heap.alloc_object(Some(obj_proto));
    let ctor_proto_for_closure = ctor_proto;
    let host_fn = HostFunction::new("HostCtor", |_rt, _realm, _this, _args| {
        Ok(JsValue::from_int32(7))
    })
    .with_constructor(move |rt, _realm, _args, _new_target| {
        let obj = rt.heap.alloc_object(Some(ctor_proto_for_closure));
        Ok(JsValue::from_object(obj))
    })
    .with_constructor_prototype(ctor_proto);
    let fn_val = rt.alloc_host_object(host_fn);
    rt.set_global_str(realm, "HostCtor", fn_val);

    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        const throwsType = (fn) => { try { fn(); return false; } catch (e) { return e instanceof TypeError; } };
        out.push("init=" + [Object.isExtensible(HostCtor), Object.isSealed(HostCtor), Object.isFrozen(HostCtor), Object.getOwnPropertyDescriptor(HostCtor, "prototype").writable].join(":"));
        out.push("call=" + HostCtor() + ":" + (new HostCtor() instanceof HostCtor));
        const sealed = Object.seal(HostCtor);
        out.push("seal=" + [sealed === HostCtor, Object.isExtensible(HostCtor), Object.isSealed(HostCtor), Object.isFrozen(HostCtor), Object.getOwnPropertyDescriptor(HostCtor, "prototype").writable].join(":"));
        const frozen = Object.freeze(HostCtor);
        out.push("freeze=" + [frozen === HostCtor, Object.isExtensible(HostCtor), Object.isSealed(HostCtor), Object.isFrozen(HostCtor), Object.getOwnPropertyDescriptor(HostCtor, "prototype").writable].join(":"));
        out.push("frozenOps=" + [throwsType(() => { "use strict"; HostCtor.prototype = {}; }), Reflect.defineProperty(HostCtor, "prototype", { writable: true }), HostCtor(), new HostCtor() instanceof HostCtor].join(":"));
        out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "init=true:false:false:true",
            "call=7:true",
            "seal=true:false:true:false:true",
            "freeze=true:false:true:true:false",
            "frozenOps=true:false:7:true",
        ]
        .join("|")
    );

    // A HostFunction without a constructor prototype has no own properties,
    // so preventExtensions makes it both sealed and frozen.
    let plain = HostFunction::new("plain", |_rt, _realm, _this, _args| {
        Ok(JsValue::from_int32(1))
    });
    let plain_val = rt.alloc_host_object(plain);
    rt.set_global_str(realm, "plain", plain_val);
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const before = [Object.isExtensible(plain), Object.isSealed(plain), Object.isFrozen(plain)].join(":");
        Object.preventExtensions(plain);
        const after = [Object.isExtensible(plain), Object.isSealed(plain), Object.isFrozen(plain), plain()].join(":");
        before + "|" + after;
        "#,
    );
    assert_eq!(out, "true:false:false|false:true:true:1");
}

#[test]
fn host_freeze_seal_survive_stress_gc() {
    let mut rt = make_rt(true);
    let realm = rt.default_realm();
    let _state = setup_host(&mut rt, realm, true);
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        for (let i = 0; i < 40; i++) {
            h["p" + i] = i;
        }
        Object.seal(h);
        const sealed = Object.isSealed(h) && !Object.isFrozen(h) && !Object.isExtensible(h);
        Object.freeze(h);
        const frozen = Object.isFrozen(h) && Object.isSealed(h) && Object.getOwnPropertyDescriptor(h, "p1").writable === false;
        sealed + ":" + frozen;
        "#,
    );
    assert_eq!(out, "true:true");
}
