use js_vm::{BufferHostHooks, HostFunction, JsValue, RealmId, Runtime};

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

#[test]
fn in_operator_supports_functions_native_fns_and_objects() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        const fn = function named(a, b) {};
        const arrow = () => {};
        const bound = fn.bind(null);
        out.push("array=" + ("prototype" in Array) + ":" + ("isArray" in Array));
        out.push("object=" + ("prototype" in Object));
        out.push("fn-x=" + ("x" in fn));
        out.push("fn-proto=" + ("prototype" in fn));
        out.push("fn-call=" + ("call" in fn));
        out.push("fn-toString=" + ("toString" in fn));
        out.push("fn-name-len=" + ("name" in fn) + ":" + ("length" in fn));
        delete fn.name;
        delete fn.length;
        out.push("fn-deleted=" + ("name" in fn) + ":" + ("length" in fn));
        out.push("arrow-proto=" + ("prototype" in arrow) + ":" + ("call" in arrow));
        out.push("max-call=" + ("call" in Math.max) + ":" + ("prototype" in Math.max));
        out.push("max-name-len=" + ("name" in Math.max) + ":" + ("length" in Math.max));
        out.push("bound=" + ("prototype" in bound) + ":" + ("call" in bound) + ":" + ("name" in bound));
        out.push("fnProto=" + ("bind" in Function.prototype) + ":" + ("prototype" in Function.prototype));
        const arr = [1, 2];
        arr.meta = 3;
        out.push("arr=" + (0 in arr) + ":" + (2 in arr) + ":" + ("length" in arr) + ":" + ("map" in arr) + ":" + ("meta" in arr) + ":" + (Symbol.iterator in arr));
        const obj = { a: 1 };
        out.push("obj=" + ("a" in obj) + ":" + ("toString" in obj) + ":" + ("b" in obj));
        const px = new Proxy({ a: 1 }, { has(t, k) { return k === "virtual" || k in t; } });
        out.push("proxy=" + ("a" in px) + ":" + ("virtual" in px) + ":" + ("missing" in px));
        const fnProxy = new Proxy(fn, {});
        const maxProxy = new Proxy(Math.max, {});
        out.push("proxyFn=" + ("prototype" in fnProxy) + ":" + ("call" in fnProxy) + ":" + ("call" in maxProxy));
        out.push("reflect=" + Reflect.has(fn, "prototype") + ":" + Reflect.has(arrow, "prototype") + ":" + Reflect.has(Array, "prototype") + ":" + Reflect.has(Math.max, "call"));
        out.push("arrowOwn=" + arrow.hasOwnProperty("prototype") + ":" + (typeof Object.getOwnPropertyDescriptor(arrow, "prototype")));
        out.push("arrowGet=" + (typeof arrow.prototype));
        for (const prim of [1, "x", true, null, undefined, Symbol("s"), 1n]) {
            try {
                "a" in prim;
                out.push("prim-no-throw");
            } catch (e) {
                out.push("prim=" + (e instanceof TypeError));
            }
        }
        out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "array=true:true",
            "object=true",
            "fn-x=false",
            "fn-proto=true",
            "fn-call=true",
            "fn-toString=true",
            "fn-name-len=true:true",
            "fn-deleted=false:false",
            "arrow-proto=false:true",
            "max-call=true:false",
            "max-name-len=true:true",
            "bound=false:true:true",
            "fnProto=true:false",
            "arr=true:false:true:true:true:true",
            "obj=true:true:false",
            "proxy=true:true:false",
            "proxyFn=true:true:true",
            "reflect=true:false:true:true",
            "arrowOwn=false:undefined",
            "arrowGet=undefined",
            "prim=true",
            "prim=true",
            "prim=true",
            "prim=true",
            "prim=true",
            "prim=true",
            "prim=true",
        ]
        .join("|")
    );
}

#[test]
fn in_operator_supports_host_objects() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    let ctor_proto = rt.heap.alloc_object(Some(obj_proto));
    let host_fn = HostFunction::new("hostFn", |_rt, _realm, _this, _args| {
        Ok(JsValue::from_int32(1))
    })
    .with_constructor(|_rt, _realm, _args, _new_target| Ok(JsValue::UNDEFINED))
    .with_constructor_prototype(ctor_proto);
    let host_val = rt.alloc_host_object(host_fn);
    rt.set_global_str(realm, "hostFn", host_val);

    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        out.push("own=" + ("prototype" in hostFn));
        out.push("inherited=" + ("call" in hostFn) + ":" + ("toString" in hostFn));
        out.push("missing=" + ("missing" in hostFn));
        out.push("reflect=" + Reflect.has(hostFn, "prototype"));
        out.join("|");
        "#,
    );
    assert_eq!(
        out,
        "own=true|inherited=true:true|missing=false|reflect=true"
    );
}

#[test]
fn class_static_setters_receive_constructor_function_receiver() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        class V {
            static set prefix(t) {
                out.push("V=" + (this === V) + ":" + typeof this + ":" + t);
            }
            static get val() {
                return this === V;
            }
        }
        V.prefix = "a";
        V["prefix"] = "b";
        out.push("get=" + V.val);
        Reflect.set(V, "prefix", "c");
        const recv = {};
        Reflect.set(V, "prefix", "d", recv);
        Object.defineProperty(V, "dyn", {
            configurable: true,
            set(v) { out.push("dyn=" + (this === V) + ":" + typeof this + ":" + v); },
        });
        V.dyn = 1;
        Reflect.set(V, "dyn", 2);

        Object.defineProperty(Array, "tag", {
            configurable: true,
            set(v) { out.push("Array=" + (this === Array) + ":" + typeof this + ":" + v); },
        });
        Array.tag = "x";
        Reflect.set(Array, "tag", "y");

        function F() {}
        Object.defineProperty(F, "p", {
            configurable: true,
            set(v) { out.push("F=" + (this === F) + ":" + typeof this + ":" + v); },
        });
        F.p = 3;
        Reflect.set(F, "p", 4);

        class Base {
            static set s(v) {
                out.push("Base=" + (this === Base) + ":" + (this === Sub) + ":" + typeof this + ":" + v);
            }
        }
        class Sub extends Base {}
        Sub.s = 5;
        Reflect.set(Sub, "s", 6);
        class Derived extends Base {
            static run() { super.s = 7; }
        }
        Derived.run();
        out.push("derived=" + (Derived.s === undefined));

        class Inst {
            set q(v) {
                out.push("inst=" + (this instanceof Inst) + ":" + typeof this + ":" + v);
            }
        }
        const inst = new Inst();
        inst.q = 8;
        Reflect.set(inst, "q", 9);

        const obj = {};
        Object.defineProperty(obj, "z", {
            configurable: true,
            set(v) { out.push("obj=" + (this === obj) + ":" + typeof this + ":" + v); },
        });
        obj.z = 10;
        out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "V=true:function:a",
            "V=true:function:b",
            "get=true",
            "V=true:function:c",
            "V=false:object:d",
            "dyn=true:function:1",
            "dyn=true:function:2",
            "Array=true:function:x",
            "Array=true:function:y",
            "F=true:function:3",
            "F=true:function:4",
            "Base=false:true:function:5",
            "Base=false:true:function:6",
            "Base=false:false:function:7",
            "derived=true",
            "inst=true:object:8",
            "inst=true:object:9",
            "obj=true:object:10",
        ]
        .join("|")
    );
}

#[test]
fn class_static_setter_babel_private_static_field_helper() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        function _defineProperty(e, r, t) {
            return (r in e)
                ? Object.defineProperty(e, r, { value: t, enumerable: true, configurable: true, writable: true })
                : (e[r] = t), e;
        }
        function _assertStaticReceiver(receiver, ctor) {
            if (receiver !== ctor) {
                throw new TypeError("Private static access needs the class as receiver");
            }
            return receiver;
        }
        class V {
            static #prefix = "";
            static set prefix(t) {
                _assertStaticReceiver(this, V);
                V.#prefix = t;
            }
            static get prefix() { return V.#prefix; }
            static #secret = 1;
            static hasSecret(o) { return #secret in o; }
        }
        V.prefix = "a";
        out.push("prefix=" + V.prefix);
        V.prefix = "b";
        out.push("prefix2=" + V.prefix);
        out.push("brand=" + V.hasSecret(V) + ":" + V.hasSecret({}));
        class W {}
        _defineProperty(W, "x", 1);
        _defineProperty(W, "x", 2);
        out.push("define=" + W.x + ":" + ("x" in W));
        out.join("|");
        "#,
    );
    assert_eq!(out, "prefix=a|prefix2=b|brand=true:false|define=2:true");
}

#[test]
fn in_and_static_setters_survive_stress_gc() {
    let mut rt = make_rt(true);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        for (let i = 0; i < 20; i++) {
            function f() {}
            Object.defineProperty(f, "v", {
                configurable: true,
                set(x) { out.push((this === f) + ":" + x); },
            });
            if (!("prototype" in f) || "missing" in f) throw new Error("fn in");
            f.v = i;
            const arr = [i];
            arr.extra = i;
            if (!(0 in arr && "extra" in arr && "map" in arr && Symbol.iterator in arr)) {
                throw new Error("array in");
            }
            const proxy = new Proxy(f, {});
            if (!("call" in proxy) || !("prototype" in proxy)) throw new Error("proxy in");
            const bound = f.bind(null);
            if ("prototype" in bound || !("call" in bound)) throw new Error("bound in");
            class C {
                static set s(x) { out.push("C=" + (this === C) + ":" + x); }
            }
            C.s = i;
            const obj = {};
            Object.defineProperty(obj, "p", {
                configurable: true,
                set(x) { if (this !== obj) throw new Error("receiver"); },
            });
            obj.p = i;
            const junk = [];
            for (let j = 0; j < 4; j++) junk.push({ j, s: "x" + j });
        }
        out.length + "|" + out[0] + "|" + out[out.length - 1];
        "#,
    );
    assert_eq!(out, "40|true:0|C=true:19");
}

#[test]
fn issue2_switch_lexical_hoisting_reproducer() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        function f(x) {
            switch (x) {
                case 1:
                    let a = 1;
                    return a;
                case 2:
                    const b = 2;
                    return b;
                default:
                    return 0;
            }
        }
        f(1) + ":" + f(2) + ":" + f(3);
        "#,
    );
    assert_eq!(out, "1:2:0");
}
