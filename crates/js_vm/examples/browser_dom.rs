#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use js_vm::builtins::promise::{alloc_promise, resolve_promise};
use js_vm::{
    AtomId, HostFunction, HostHooks, HostObject, HostPropertyDescriptor, JsValue, ObjectId,
    PropKey, PropertyFlags, RealmId, Runtime, TraceSink, VmError,
};

struct BrowserHooks {
    logs: Vec<String>,
}

impl HostHooks for BrowserHooks {
    fn console_log(&mut self, line: &str) {
        println!("[console] {line}");
        self.logs.push(line.to_string());
    }

    fn now_millis(&self) -> f64 {
        0.0
    }
}

struct DomElement {
    tag: String,
    id: String,
    text: String,
    children: Vec<JsValue>,
    listeners: HashMap<String, Vec<JsValue>>,
    elem_proto: ObjectId,
}

impl DomElement {
    fn new(tag: &str, elem_proto: ObjectId) -> Self {
        Self {
            tag: tag.to_ascii_uppercase(),
            id: String::new(),
            text: String::new(),
            children: Vec::new(),
            listeners: HashMap::new(),
            elem_proto,
        }
    }
}

impl HostObject for DomElement {
    fn type_name(&self) -> &str {
        "Element"
    }

    fn prototype(&self, _rt: &Runtime, _realm: RealmId) -> Option<ObjectId> {
        Some(self.elem_proto)
    }

    fn get_prop(
        &self,
        rt: &mut Runtime,
        _realm: RealmId,
        key: AtomId,
    ) -> Result<Option<JsValue>, VmError> {
        match rt.atoms.get(key) {
            "tagName" => Ok(Some(rt.alloc_string_value(&self.tag))),
            "id" => Ok(Some(rt.alloc_string_value(&self.id))),
            _ => Ok(None),
        }
    }

    fn set_prop(
        &mut self,
        rt: &mut Runtime,
        _realm: RealmId,
        key: AtomId,
        value: JsValue,
    ) -> Result<bool, VmError> {
        if rt.atoms.get(key) == "id" {
            self.id = rt.format_value(value);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn own_keys(&self, rt: &mut Runtime, _realm: RealmId) -> Result<Vec<PropKey>, VmError> {
        Ok(vec![
            PropKey::Atom(rt.intern("tagName")),
            PropKey::Atom(rt.intern("id")),
        ])
    }

    fn get_own_property_descriptor(
        &self,
        rt: &mut Runtime,
        _realm: RealmId,
        key: PropKey,
    ) -> Result<Option<HostPropertyDescriptor>, VmError> {
        match key {
            PropKey::Atom(atom) if rt.atoms.get(atom) == "tagName" => Ok(Some(
                HostPropertyDescriptor::data(rt.alloc_string_value(&self.tag))
                    .writable(false)
                    .enumerable(true)
                    .configurable(false),
            )),
            PropKey::Atom(atom) if rt.atoms.get(atom) == "id" => Ok(Some(
                HostPropertyDescriptor::data(rt.alloc_string_value(&self.id))
                    .writable(true)
                    .enumerable(true)
                    .configurable(true),
            )),
            _ => Ok(None),
        }
    }

    fn trace(&self, tracer: &mut dyn TraceSink) {
        tracer.mark_object(self.elem_proto);
        for &child in &self.children {
            tracer.mark_value(child);
        }
        for cbs in self.listeners.values() {
            for &cb in cbs {
                tracer.mark_value(cb);
            }
        }
    }
}

struct DomDocument {
    body: JsValue,
    elem_proto: ObjectId,
    doc_proto: ObjectId,
}

impl HostObject for DomDocument {
    fn type_name(&self) -> &str {
        "Document"
    }

    fn prototype(&self, _rt: &Runtime, _realm: RealmId) -> Option<ObjectId> {
        Some(self.doc_proto)
    }

    fn get_prop(
        &self,
        rt: &mut Runtime,
        _realm: RealmId,
        key: AtomId,
    ) -> Result<Option<JsValue>, VmError> {
        if rt.atoms.get(key) == "body" {
            Ok(Some(self.body))
        } else {
            Ok(None)
        }
    }

    fn trace(&self, tracer: &mut dyn TraceSink) {
        tracer.mark_value(self.body);
        tracer.mark_object(self.elem_proto);
        tracer.mark_object(self.doc_proto);
    }
}

fn elem_append_child(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let child = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    rt.write_barrier(child);
    let appended = rt
        .with_host_object_mut::<DomElement, ()>(this, |el| el.children.push(child))
        .is_some();
    if !appended {
        return Err(VmError::TypeError(
            "appendChild called on non-Element".into(),
        ));
    }
    Ok(child)
}

fn elem_add_event_listener(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let event_name = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_default();
    let cb = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
    if !cb.is_function() {
        return Err(VmError::TypeError(
            "event listener must be a function".into(),
        ));
    }
    rt.write_barrier(cb);
    let ok = rt
        .with_host_object_mut::<DomElement, ()>(this, |el| {
            el.listeners.entry(event_name).or_default().push(cb);
        })
        .is_some();
    if !ok {
        return Err(VmError::TypeError(
            "addEventListener called on non-Element".into(),
        ));
    }
    Ok(JsValue::UNDEFINED)
}

fn elem_dispatch_event(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let event_name = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_default();
    let listeners = rt
        .with_host_object::<DomElement, Vec<JsValue>>(this, |el| {
            el.listeners.get(&event_name).cloned().unwrap_or_default()
        })
        .ok_or_else(|| VmError::TypeError("dispatchEvent called on non-Element".into()))?;

    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    let ev = rt.heap.alloc_object(Some(obj_proto));
    let type_atom = rt.intern("type");
    let type_val = rt.alloc_string_value(&event_name);
    rt.heap.set_own_property(ev, type_atom, type_val);
    let ev_val = JsValue::from_object(ev);

    let root_mark = rt.push_root(this);
    rt.push_root(ev_val);
    for cb in listeners {
        rt.push_root(cb);
        rt.call_value(realm, cb, this, &[ev_val])?;
    }
    rt.pop_roots(root_mark);
    Ok(JsValue::TRUE)
}

fn elem_get_text(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let text = rt
        .with_host_object::<DomElement, String>(this, |el| el.text.clone())
        .ok_or_else(|| VmError::TypeError("textContent called on non-Element".into()))?;
    Ok(rt.alloc_string_value(&text))
}

fn elem_set_text(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let val = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_default();
    let ok = rt
        .with_host_object_mut::<DomElement, ()>(this, |el| el.text = val)
        .is_some();
    if !ok {
        return Err(VmError::TypeError(
            "textContent called on non-Element".into(),
        ));
    }
    Ok(JsValue::UNDEFINED)
}

fn elem_ctor(
    _rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Err(VmError::TypeError("Illegal constructor".into()))
}

fn doc_create_element(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let tag = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_default();
    let elem_proto = rt
        .with_host_object::<DomDocument, ObjectId>(this, |d| d.elem_proto)
        .ok_or_else(|| VmError::TypeError("createElement called on non-Document".into()))?;
    Ok(rt.alloc_host_object(DomElement::new(&tag, elem_proto)))
}

fn host_fetch(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let url = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_default();
    let body_text = match url.as_str() {
        "/api/greeting" => "Hello from Rust browser host!",
        _ => "Not Found",
    };
    let status = if url == "/api/greeting" { 200 } else { 404 };

    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    let resp = rt.heap.alloc_object(Some(obj_proto));
    let status_atom = rt.intern("status");
    let body_atom = rt.intern("_body");
    let body_val = rt.alloc_string_value(body_text);
    rt.heap
        .set_own_property(resp, status_atom, JsValue::from_int32(status));
    rt.heap.set_own_property(resp, body_atom, body_val);
    rt.define_method(resp, "text", resp_text);

    let p = alloc_promise(rt, realm);
    resolve_promise(rt, p, JsValue::from_object(resp))?;
    Ok(JsValue::from_object(p))
}

fn resp_text(
    rt: &mut Runtime,
    realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let body = if let Some(obj_id) = this.as_object() {
        let atom = rt.intern("_body");
        rt.heap.get_property(obj_id, atom)
    } else {
        JsValue::UNDEFINED
    };
    let p = alloc_promise(rt, realm);
    resolve_promise(rt, p, body)?;
    Ok(JsValue::from_object(p))
}

fn main() -> Result<(), VmError> {
    let mut rt = Runtime::new(Box::new(BrowserHooks { logs: Vec::new() }));
    let realm = rt.default_realm();

    let obj_proto = rt.realms[realm.0 as usize].object_proto;

    // Element constructor & prototype
    let elem_proto = rt.heap.alloc_object(Some(obj_proto));
    rt.define_method(elem_proto, "appendChild", elem_append_child);
    rt.define_method(elem_proto, "addEventListener", elem_add_event_listener);
    rt.define_method(elem_proto, "dispatchEvent", elem_dispatch_event);
    rt.define_accessor_fns(
        elem_proto,
        "textContent",
        Some(elem_get_text),
        Some(elem_set_text),
    );
    let elem_atom = rt.intern("Element");
    let elem_ctor_id = rt.heap.register_native_ctor(elem_atom, elem_ctor);
    let elem_backing = rt
        .heap
        .ensure_native_backing_object(elem_ctor_id, obj_proto);
    rt.heap.set_own_property_with_flags(
        elem_backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(elem_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.set_global(realm, elem_atom, JsValue::from_native_fn(elem_ctor_id));

    // Document & shared body Rc<RefCell<DomElement>>
    let doc_proto = rt.heap.alloc_object(Some(obj_proto));
    rt.define_method(doc_proto, "createElement", doc_create_element);
    let body_rc = Rc::new(RefCell::new(DomElement::new("body", elem_proto)));
    let body_val = rt.alloc_shared_host_object(Rc::clone(&body_rc));
    let doc_val = rt.alloc_host_object(DomDocument {
        body: body_val,
        elem_proto,
        doc_proto,
    });
    rt.set_global_str(realm, "document", doc_val);
    rt.define_global_fn(realm, "fetch", host_fetch);

    // Stateful callable host object: the captured label is traced by GC.
    let label_state = Rc::new(RefCell::new(rt.alloc_string_value("JS + Rust host")));
    let label_cb = Rc::clone(&label_state);
    let label_trace = Rc::clone(&label_state);
    let host_label = HostFunction::new("hostLabel", move |_rt, _realm, _this, _args| {
        let value = *label_cb.borrow();
        Ok(value)
    })
    .with_trace(move |sink| {
        sink.mark_value(*label_trace.borrow());
    });
    let host_label_val = rt.alloc_host_object(host_label);
    rt.set_global_str(realm, "hostLabel", host_label_val);

    // Execute page script
    let page_js = r#"
        const btn = document.createElement("button");
        btn.id = "greet-btn";
        if (typeof hostLabel !== "function" || hostLabel() !== "JS + Rust host") {
            throw new Error("stateful host function failed");
        }
        if (!Object.keys(btn).includes("id") || !Object.keys(btn).includes("tagName")) {
            throw new Error("host ownKeys enumeration failed");
        }
        if (Object.getOwnPropertyDescriptor(btn, "tagName").writable !== false) {
            throw new Error("host property descriptor failed");
        }
        btn.textContent = "Loading...";
        document.body.appendChild(btn);

        btn.addEventListener("click", (ev) => {
            btn.textContent = `[${ev.type}] ${btn.textContent}`;
            console.log("clicked:", btn.tagName, btn instanceof Element, btn.textContent);
        });

        async function loadGreeting() {
            const res = await fetch("/api/greeting");
            const msg = await res.text();
            btn.textContent = `${res.status}: ${msg}`;
        }

        loadGreeting();
    "#;
    rt.eval_script(realm, page_js, false)?;
    rt.drain_microtasks(realm)?;

    // Simulate a user click dispatched from the browser's UI/input layer
    let btn_val = body_rc.borrow().children[0];
    let dispatch_atom = rt.intern("dispatchEvent");
    let dispatch_fn = rt.heap.get_property(elem_proto, dispatch_atom);
    let click_arg = rt.alloc_string_value("click");
    rt.call_value(realm, dispatch_fn, btn_val, &[click_arg])?;
    rt.drain_microtasks(realm)?;

    // Step incremental GC between browser animation frames
    while !rt.gc_step(16) {}

    rt.eval_script(
        realm,
        "if (hostLabel() !== 'JS + Rust host') throw new Error('host function state lost');",
        false,
    )?;

    // Inspect the updated DOM directly from Rust via Rc<RefCell<DomElement>>
    let final_text = rt
        .with_host_object::<DomElement, String>(btn_val, |el| el.text.clone())
        .expect("button must be a DomElement");
    let final_id = rt
        .with_host_object::<DomElement, String>(btn_val, |el| el.id.clone())
        .expect("button must be a DomElement");

    println!("[rust] button#{final_id}.textContent = {final_text:?}");
    assert_eq!(final_id, "greet-btn");
    assert_eq!(final_text, "[click] 200: Hello from Rust browser host!");
    Ok(())
}
