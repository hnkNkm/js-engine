use std::sync::{Arc, Mutex};

use js_vm::{HostHooks, ObjectId, RealmId, Runtime};

fn module_prop(rt: &mut Runtime, realm: RealmId, ns: ObjectId, name: &str) -> String {
    let val = rt
        .get_object_prop_str(realm, ns, name)
        .unwrap_or_else(|e| panic!("missing module export {name}: {}", rt.format_error(&e)));
    rt.format_value(val)
}

#[derive(Default)]
struct HookLog {
    loads: Vec<(Vec<u16>, Vec<u16>)>,
    resolves: Vec<(Vec<u16>, Vec<u16>)>,
}

struct Utf16ModuleHooks {
    log: Arc<Mutex<HookLog>>,
}

fn hex_id(units: &[u16]) -> String {
    let mut id = String::from("mod:");
    for &unit in units {
        id.push_str(&format!("{unit:04x}"));
    }
    id
}

fn spec_units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn surrogate_spec(unit: u16) -> Vec<u16> {
    let mut units = spec_units("./");
    units.push(unit);
    units.extend(spec_units(".mjs"));
    units
}

impl HostHooks for Utf16ModuleHooks {
    fn console_log(&mut self, _line: &str) {}
    fn now_millis(&self) -> f64 {
        0.0
    }

    fn load_module_utf16(
        &mut self,
        referrer: &[u16],
        specifier: &[u16],
    ) -> Result<(String, String), String> {
        self.log
            .lock()
            .unwrap()
            .loads
            .push((referrer.to_vec(), specifier.to_vec()));
        let source = if specifier.contains(&0xD801) {
            "import { z } from \"./\\uD805.mjs\"; export const x = z + 36;"
        } else if specifier.contains(&0xD802) {
            "export const y = 42;"
        } else if specifier.contains(&0xD803) {
            "export const w = 9;"
        } else if specifier.contains(&0xD805) {
            "export const z = 5;"
        } else {
            return Err(format!(
                "unexpected specifier units: {:?}",
                String::from_utf16_lossy(specifier)
            ));
        };
        Ok((hex_id(specifier), source.to_string()))
    }

    fn resolve_module_utf16(&mut self, referrer: &[u16], specifier: &[u16]) -> Option<String> {
        self.log
            .lock()
            .unwrap()
            .resolves
            .push((referrer.to_vec(), specifier.to_vec()));
        if specifier.contains(&0xD804) {
            Some("resolved-d804".into())
        } else {
            None
        }
    }
}

#[test]
fn static_dynamic_and_import_meta_resolve_preserve_lone_surrogates() {
    let log = Arc::new(Mutex::new(HookLog::default()));
    let hooks = Utf16ModuleHooks { log: log.clone() };
    let mut rt = Runtime::new(Box::new(hooks));
    rt.set_stress_gc(true);
    let realm = rt.default_realm();
    let main_source = r#"
        import { x } from "./\uD801.mjs";
        const dyn = await import("./\uD802.mjs");
        const dynObj = await import({ toString() { return "./\uD803.mjs"; } });
        export const total = x + dyn.y;
        export const objectDynamic = dynObj.w;
        export const resolved = import.meta.resolve("./\uD804.mjs");
        export const unresolved = import.meta.resolve("./plain.mjs");
    "#;
    let ns = rt
        .eval_module(realm, "", "main.mjs", Some(main_source), false)
        .expect("module eval");
    rt.drain_microtasks(realm).expect("drain module");
    assert_eq!(module_prop(&mut rt, realm, ns, "total"), "83");
    assert_eq!(module_prop(&mut rt, realm, ns, "objectDynamic"), "9");
    assert_eq!(module_prop(&mut rt, realm, ns, "resolved"), "resolved-d804");
    assert_eq!(module_prop(&mut rt, realm, ns, "unresolved"), "./plain.mjs");

    let log = log.lock().unwrap();
    let d801 = surrogate_spec(0xD801);
    let d802 = surrogate_spec(0xD802);
    let d803 = surrogate_spec(0xD803);
    let d805 = surrogate_spec(0xD805);
    let main_referrer = spec_units("main.mjs");
    let d801_referrer = spec_units(&hex_id(&d801));

    let find_load = |spec: &[u16]| {
        log.loads
            .iter()
            .find(|(_, actual)| actual == spec)
            .unwrap_or_else(|| panic!("missing load call for {spec:?}"))
    };
    let (r801, s801) = find_load(&d801);
    assert_eq!(r801, &main_referrer);
    assert_eq!(s801, &d801);
    let (r802, s802) = find_load(&d802);
    assert_eq!(r802, &main_referrer);
    assert_eq!(s802, &d802);
    let (r803, s803) = find_load(&d803);
    assert_eq!(r803, &main_referrer);
    assert_eq!(s803, &d803);
    let (r805, s805) = find_load(&d805);
    assert_eq!(r805, &d801_referrer);
    assert_eq!(s805, &d805);

    let find_resolve = |spec: &[u16]| {
        log.resolves
            .iter()
            .find(|(_, actual)| actual == spec)
            .unwrap_or_else(|| panic!("missing resolve call for {spec:?}"))
    };
    let d804 = surrogate_spec(0xD804);
    let (_, s804) = find_resolve(&d804);
    assert_eq!(s804, &d804);
    let (_, splain) = find_resolve(&spec_units("./plain.mjs"));
    assert_eq!(splain, &spec_units("./plain.mjs"));
}

struct LegacyModuleHooks;

impl HostHooks for LegacyModuleHooks {
    fn console_log(&mut self, _line: &str) {}
    fn now_millis(&self) -> f64 {
        0.0
    }
    fn load_module(
        &mut self,
        _referrer: &str,
        specifier: &str,
    ) -> Result<(String, String), String> {
        if specifier == "./legacy.js" {
            Ok(("legacy.js".into(), "export const legacy = 'ok';".into()))
        } else {
            Err(format!("unexpected {specifier}"))
        }
    }
}

#[test]
fn default_utf16_hooks_delegate_to_legacy_str_hooks() {
    let mut rt = Runtime::new(Box::new(LegacyModuleHooks));
    let realm = rt.default_realm();
    let ns = rt
        .eval_module(
            realm,
            "",
            "legacy-main.js",
            Some("import { legacy } from './legacy.js'; export const out = legacy;"),
            false,
        )
        .expect("legacy module eval");
    assert_eq!(module_prop(&mut rt, realm, ns, "out"), "ok");
}
