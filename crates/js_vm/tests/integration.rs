use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use js_vm::{
    AtomId, BufferHostHooks, HostObject, JsValue, ObjectId, ObjectRecord, PropertyFlags, RealmId,
    Runtime, TraceSink, VmError,
};

fn make_rt() -> Runtime {
    Runtime::new(Box::new(BufferHostHooks::default()))
}

#[test]
fn nan_boxing_numbers_and_sso_strings() {
    assert_eq!(std::mem::size_of::<JsValue>(), 8);
    assert_eq!(std::mem::size_of::<ObjectRecord>(), 12);

    // Negative NaN and 0.0 / 0.0 must canonicalize and never collide with tags.
    let neg_nan = JsValue::from_f64(-f64::NAN);
    assert!(neg_nan.is_double());
    assert!(!neg_nan.is_tagged());
    assert!(neg_nan.as_f64().unwrap().is_nan());

    let z = std::hint::black_box(0.0_f64);
    let div_zero = JsValue::from_f64(z / z);
    assert!(div_zero.is_double());
    assert!(div_zero.as_f64().unwrap().is_nan());

    let pos_zero = JsValue::from_f64(0.0);
    let neg_zero = JsValue::from_f64(-0.0);
    assert!(pos_zero.is_double());
    assert!(neg_zero.is_double());

    let mut rt = make_rt();
    let realm = rt.default_realm();
    assert_eq!(
        rt.eval_script(realm, "42 === 42.0", false)
            .unwrap()
            .as_bool(),
        Some(true)
    );
    assert_eq!(
        rt.eval_script(realm, "0 === -0", false).unwrap().as_bool(),
        Some(true)
    );
    assert_eq!(
        rt.eval_script(realm, "NaN === NaN", false)
            .unwrap()
            .as_bool(),
        Some(false)
    );
    assert_eq!(
        rt.eval_script(realm, "1 / 0 === Infinity", false)
            .unwrap()
            .as_bool(),
        Some(true)
    );
    assert_eq!(
        rt.eval_script(realm, "-1 / 0 === -Infinity", false)
            .unwrap()
            .as_bool(),
        Some(true)
    );

    // 6-byte inline ASCII SSO strings vs 7+ byte heap/atom strings vs UTF-16 Japanese/emoji.
    let sso = JsValue::try_from_inline_ascii("click").unwrap();
    assert!(sso.is_inline_str());
    let sso6 = JsValue::try_from_inline_ascii("abcdef").unwrap();
    assert!(sso6.is_inline_str());
    assert!(JsValue::try_from_inline_ascii("abcdefg").is_none());
    assert!(JsValue::try_from_inline_ascii("あ").is_none());

    // Cross-representation equality: SSO "div" === ("d" + "iv") heap/SSO
    let eq = rt
        .eval_script(realm, r#"("d" + "iv") === "div""#, false)
        .unwrap();
    assert_eq!(eq.as_bool(), Some(true));

    // UTF-16 Japanese + emoji string length (UTF-16 code units: 6 kanji/kana + 2 surrogate pair = 8)
    let u16_len = rt
        .eval_script(realm, r#""軽量ブラウザ🚀".length"#, false)
        .unwrap();
    assert_eq!(u16_len.as_int32(), Some(8));
}

#[test]
fn typeof_and_logical_operators() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let script = r#"
        function f() {}
        [
            typeof undefined,
            typeof null,
            typeof true,
            typeof 123,
            typeof "div",
            typeof f,
            typeof {},
            typeof [],
            null ?? 7,
            0 ?? 7,
            false || 9,
            true && 11,
            true ? 1 : 2,
            false ? 1 : 2,
        ];
    "#;
    let res = rt.eval_script(realm, script, false).unwrap();
    assert_eq!(
        rt.format_value(res),
        "undefined,object,boolean,number,string,function,object,object,7,0,9,11,1,2"
    );
}

#[test]
fn lexical_scope_tdz_and_var_hoisting() {
    let mut rt = make_rt();
    let realm = rt.default_realm();

    let shadow = rt
        .eval_script(
            realm,
            r#"
            function testShadow() {
                let x = 1;
                {
                    let x = 2;
                    if (x !== 2) return -1;
                }
                var y = 10;
                {
                    var y = 20;
                }
                return x + y;
            }
            testShadow();
            "#,
            false,
        )
        .unwrap();
    assert_eq!(shadow.as_int32(), Some(21));

    let tdz_err = rt.eval_script(
        realm,
        r#"
        function bad() {
            let a = b;
            let b = 5;
            return a;
        }
        bad();
        "#,
        false,
    );
    assert!(matches!(tdz_err, Err(VmError::Throw(_))));
}

#[test]
fn closures_upvalues_recursion_and_for_let_capture() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let res = rt
        .eval_script(
            realm,
            r#"
            function makeCounter(start) {
                let n = start;
                return () => {
                    n = n + 1;
                    return n;
                };
            }
            function fib(n) {
                if (n <= 1) return n;
                return fib(n - 1) + fib(n - 2);
            }
            function deep(a) {
                return b => c => a + b + c;
            }
            function loopClosures() {
                let fns = [];
                for (let i = 0; i < 4; i++) {
                    fns.push(() => i);
                }
                return fns[0]() * 1000 + fns[1]() * 100 + fns[2]() * 10 + fns[3]();
            }
            const c = makeCounter(10);
            const sum = c() + c() + fib(15) + deep(1)(2)(3) + loopClosures();
            sum;
            "#,
            false,
        )
        .unwrap();
    // 11 + 12 + 610 + 6 + 123 = 762
    assert_eq!(res.as_int32(), Some(762));
}

#[test]
fn shape_transitions_inline_cache_and_prototype_chain() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let script = r#"
        const proto = { z: 100 };
        const child = Object.create(proto);
        const pt = { x: 1, y: 2 };
        let total = 0;
        for (let i = 0; i < 1000; i++) {
            pt.x = i;
            total += pt.x + pt.y;
        }
        total + child.z;
    "#;
    let res = rt.eval_script(realm, script, false).unwrap();
    // sum(0..1000) + 1000*2 + 100 = 499500 + 2000 + 100 = 501600
    assert_eq!(res.as_int32(), Some(501600));
    assert!(
        rt.heap.ic_hits > 1500,
        "expected strong monomorphic IC hits, got hits={} misses={}",
        rt.heap.ic_hits,
        rt.heap.ic_misses
    );
}

#[test]
fn stress_gc_and_collection_reclaims_garbage() {
    let mut rt = make_rt();
    rt.set_stress_gc(true);
    let realm = rt.default_realm();

    let before = rt.heap.live_object_count();
    let res = rt
        .eval_script(
            realm,
            r#"
            function makeAdder(x) {
                const holder = { value: x };
                return y => holder.value + y;
            }
            let acc = 0;
            for (let i = 0; i < 60; i++) {
                const tmp = { a: i, b: i + 1 };
                const fn = makeAdder(tmp.a);
                acc += fn(tmp.b);
            }
            acc;
            "#,
            false,
        )
        .unwrap();
    // sum_{i=0..60} (2*i + 1) = 60^2 = 3600
    assert_eq!(res.as_int32(), Some(3600));
    assert!(rt.heap.gc_collections > 50);

    rt.collect_garbage();
    let after = rt.heap.live_object_count();
    assert!(
        after <= before + 2,
        "expected temporary objects to be swept: before={before}, after={after}"
    );
}

struct MockDomElement {
    listener: JsValue,
    listener_atom: AtomId,
    dropped_flag: Arc<Mutex<bool>>,
}

impl Drop for MockDomElement {
    fn drop(&mut self) {
        *self.dropped_flag.lock().unwrap() = true;
    }
}

impl HostObject for MockDomElement {
    fn type_name(&self) -> &str {
        "HTMLDivElement"
    }

    fn get_prop(
        &self,
        _rt: &mut Runtime,
        _realm: RealmId,
        key: AtomId,
    ) -> Result<Option<JsValue>, VmError> {
        if key == self.listener_atom {
            Ok(Some(self.listener))
        } else {
            Ok(None)
        }
    }

    fn set_prop(
        &mut self,
        _rt: &mut Runtime,
        _realm: RealmId,
        key: AtomId,
        value: JsValue,
    ) -> Result<bool, VmError> {
        if key == self.listener_atom {
            self.listener = value;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn trace(&self, tracer: &mut dyn TraceSink) {
        tracer.mark_value(self.listener);
    }
}

#[test]
fn host_object_dom_cycle_is_collected_by_tracing_gc() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let listener_atom = rt.atoms.intern("onclick");
    let el_atom = rt.atoms.intern("el");
    let dropped = Arc::new(Mutex::new(false));

    let el = rt.alloc_host_object(MockDomElement {
        listener: JsValue::UNDEFINED,
        listener_atom,
        dropped_flag: Arc::clone(&dropped),
    });
    rt.set_global(realm, el_atom, el);

    // Create a cycle: HostElement.onclick -> closure -> wrapper -> HostElement
    rt.eval_script(
        realm,
        r#"
        const wrapper = { node: el };
        el.onclick = () => wrapper.node;
        "#,
        false,
    )
    .unwrap();

    // Still reachable via global `el`.
    rt.collect_garbage();
    assert!(!*dropped.lock().unwrap());

    // Break root reference: cycle must now be collected.
    rt.set_global(realm, el_atom, JsValue::UNDEFINED);
    rt.eval_script(realm, "wrapper = undefined;", false)
        .unwrap();
    rt.collect_garbage();
    assert!(*dropped.lock().unwrap(), "DOM <-> JS closure cycle leaked!");
}

struct ProtoElement {
    tag: String,
    proto: ObjectId,
}

impl HostObject for ProtoElement {
    fn type_name(&self) -> &str {
        "Element"
    }

    fn prototype(&self, _rt: &Runtime, _realm: RealmId) -> Option<ObjectId> {
        Some(self.proto)
    }

    fn get_prop(
        &self,
        rt: &mut Runtime,
        _realm: RealmId,
        key: AtomId,
    ) -> Result<Option<JsValue>, VmError> {
        if rt.atoms.get(key) == "tagName" {
            Ok(Some(rt.alloc_string_value(&self.tag)))
        } else {
            Ok(None)
        }
    }

    fn set_prop(
        &mut self,
        rt: &mut Runtime,
        _realm: RealmId,
        key: AtomId,
        value: JsValue,
    ) -> Result<bool, VmError> {
        if rt.atoms.get(key) == "tagName" {
            self.tag = rt.format_value(value).to_uppercase();
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn trace(&self, tracer: &mut dyn TraceSink) {
        tracer.mark_object(self.proto);
    }
}

fn elem_describe(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let prefix = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_default();
    let tag = rt
        .with_host_object::<ProtoElement, String>(this, |e| e.tag.clone())
        .ok_or_else(|| VmError::TypeError("not an Element".into()))?;
    Ok(rt.alloc_string_value(&format!("{prefix}<{tag}>")))
}

fn elem_tag_len(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let len = rt
        .with_host_object::<ProtoElement, i32>(this, |e| e.tag.len() as i32)
        .ok_or_else(|| VmError::TypeError("not an Element".into()))?;
    Ok(JsValue::from_int32(len))
}

fn elem_ctor(
    _rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Err(VmError::TypeError("Illegal constructor".into()))
}

#[test]
fn host_object_prototype_methods_instanceof_and_shared_rc() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    rt.set_stress_gc(true);

    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    let elem_proto = rt.heap.alloc_object(Some(obj_proto));
    rt.define_method(elem_proto, "describe", elem_describe);
    rt.define_accessor_fns(elem_proto, "tagLength", Some(elem_tag_len), None);

    let elem_atom = rt.intern("Element");
    let ctor_id = rt.heap.register_native_ctor(elem_atom, elem_ctor);
    let backing = rt.heap.ensure_native_backing_object(ctor_id, obj_proto);
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(elem_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.set_global(realm, elem_atom, JsValue::from_native_fn(ctor_id));

    let shared = Rc::new(RefCell::new(ProtoElement {
        tag: "SECTION".to_string(),
        proto: elem_proto,
    }));
    let el_val = rt.alloc_shared_host_object(Rc::clone(&shared));
    rt.set_global_str(realm, "el", el_val);

    let out = rt
        .eval_script(
            realm,
            r#"
            const before = el.tagName;
            const len = el.tagLength;
            el.tagName = "article";
            const desc = el.describe("node:");
            [before, len, desc, "describe" in el, "tagName" in el, "missing" in el, el instanceof Element].join("|");
            "#,
            false,
        )
        .unwrap();
    assert_eq!(
        rt.format_value(out),
        "SECTION|7|node:<ARTICLE>|true|true|false|true"
    );
    assert_eq!(shared.borrow().tag, "ARTICLE");
}

#[test]
fn infinite_loop_fuel_interrupt() {
    let mut rt = make_rt();
    rt.set_max_fuel(500);
    let realm = rt.default_realm();
    let res = rt.eval_script(realm, "while (true) {}", false);
    assert_eq!(res, Err(VmError::Interrupted));
}
