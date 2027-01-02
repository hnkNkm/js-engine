#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use js_vm::{HostHooks, JsValue, RealmId, Runtime, VmError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NegativePhase {
    Parse,
    Resolution,
    Runtime,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NegativeSpec {
    pub phase: NegativePhase,
    pub error_type: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TestMeta {
    pub negative: Option<NegativeSpec>,
    pub flags: Vec<String>,
    pub includes: Vec<String>,
    pub features: Vec<String>,
}

impl TestMeta {
    pub fn has_flag(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed(String),
    Skipped(String),
    TimedOut,
    Crashed(String),
}

#[derive(Clone, Debug)]
pub struct TestResult {
    pub path: String,
    pub outcome: Outcome,
    pub features: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct RunConfig {
    pub harness_dir: Option<PathBuf>,
    pub skip_features: Vec<String>,
    pub filter: Option<String>,
    pub limit: Option<usize>,
    pub max_fuel: u64,
}

impl Default for RunConfig {
    fn default() -> Self {
        Self {
            harness_dir: None,
            skip_features: Vec::new(),
            filter: None,
            limit: None,
            max_fuel: 2_000_000,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DirStats {
    pub passed: usize,
    pub total: usize,
}

#[derive(Clone, Debug, Default)]
pub struct SuiteReport {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub timed_out: usize,
    pub crashed: usize,
    pub by_dir: BTreeMap<String, DirStats>,
    pub failing_features: HashMap<String, usize>,
    pub sample_failures: Vec<(String, String)>,
}

impl SuiteReport {
    pub fn exit_code(&self) -> i32 {
        if self.failed + self.crashed + self.timed_out > 0 {
            1
        } else {
            0
        }
    }

    pub fn pass_rate(&self) -> f64 {
        let executed = self.passed + self.failed + self.timed_out + self.crashed;
        if executed == 0 {
            0.0
        } else {
            (self.passed as f64 / executed as f64) * 100.0
        }
    }
}

const BUILTIN_PRELUDE: &str = r#"
function Test262Error(message) {
    this.name = "Test262Error";
    this.message = message || "";
}
Test262Error.prototype.toString = function() {
    return this.name + ": " + this.message;
};
function assert(mustBeTrue, message) {
    if (mustBeTrue === true) return;
    throw new Test262Error(message || "Expected true but got " + String(mustBeTrue));
}
assert.sameValue = function(actual, expected, message) {
    const same = (actual === expected)
        ? (actual !== 0 || (1 / actual) === (1 / expected))
        : (actual !== actual && expected !== expected);
    if (!same) {
        throw new Test262Error(message || ("Expected SameValue(" + String(actual) + ", " + String(expected) + ")"));
    }
};
assert.notSameValue = function(actual, unexpected, message) {
    const same = (actual === unexpected)
        ? (actual !== 0 || (1 / actual) === (1 / unexpected))
        : (actual !== actual && unexpected !== unexpected);
    if (same) {
        throw new Test262Error(message || ("Expected not SameValue(" + String(actual) + ")"));
    }
};
assert.throws = function(expectedErrorCtor, func, message) {
    let threw = false;
    try {
        func();
    } catch (err) {
        threw = true;
        if (expectedErrorCtor && err && typeof err === "object" && expectedErrorCtor.name) {
            if (err.name && err.name !== expectedErrorCtor.name) {
                throw new Test262Error(message || ("Expected " + expectedErrorCtor.name + " but got " + err.name));
            }
        }
    }
    if (!threw) {
        throw new Test262Error(message || "Expected function to throw");
    }
};
"#;

pub fn parse_frontmatter(source: &str) -> TestMeta {
    let mut meta = TestMeta::default();
    let Some(start) = source.find("/*---") else {
        return meta;
    };
    let rest = &source[start + 5..];
    let Some(end) = rest.find("---*/") else {
        return meta;
    };
    let yaml = &rest[..end];

    let mut section = "";
    let mut neg_phase: Option<NegativePhase> = None;
    let mut neg_type: Option<String> = None;

    for raw_line in yaml.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw_line.chars().take_while(|c| c.is_whitespace()).count();
        if indent == 0 {
            section = "";
            if let Some(val) = trimmed.strip_prefix("flags:") {
                parse_list_value(val, &mut meta.flags);
                if val.trim().is_empty() {
                    section = "flags";
                }
            } else if let Some(val) = trimmed.strip_prefix("includes:") {
                parse_list_value(val, &mut meta.includes);
                if val.trim().is_empty() {
                    section = "includes";
                }
            } else if let Some(val) = trimmed.strip_prefix("features:") {
                parse_list_value(val, &mut meta.features);
                if val.trim().is_empty() {
                    section = "features";
                }
            } else if trimmed.starts_with("negative:") {
                section = "negative";
            }
            continue;
        }

        if let Some(item) = trimmed.strip_prefix('-') {
            let v = unquote(item.trim());
            match section {
                "flags" => meta.flags.push(v),
                "includes" => meta.includes.push(v),
                "features" => meta.features.push(v),
                _ => {}
            }
        } else if section == "negative" {
            if let Some(p) = trimmed.strip_prefix("phase:") {
                neg_phase = match unquote(p.trim()).to_ascii_lowercase().as_str() {
                    "parse" => Some(NegativePhase::Parse),
                    "resolution" => Some(NegativePhase::Resolution),
                    "runtime" => Some(NegativePhase::Runtime),
                    _ => None,
                };
            } else if let Some(t) = trimmed.strip_prefix("type:") {
                neg_type = Some(unquote(t.trim()));
            }
        }
    }

    if let (Some(phase), Some(error_type)) = (neg_phase, neg_type) {
        meta.negative = Some(NegativeSpec { phase, error_type });
    }
    meta
}

fn parse_list_value(val: &str, out: &mut Vec<String>) {
    let t = val.trim();
    if let Some(inner) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        for part in inner.split(',') {
            let item = unquote(part.trim());
            if !item.is_empty() {
                out.push(item);
            }
        }
    }
}

fn unquote(s: &str) -> String {
    let trimmed = s.trim();
    if (trimmed.starts_with('\'') && trimmed.ends_with('\''))
        || (trimmed.starts_with('"') && trimmed.ends_with('"'))
    {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

struct Test262Hooks;

impl HostHooks for Test262Hooks {
    fn console_log(&mut self, _line: &str) {}

    fn now_millis(&self) -> f64 {
        0.0
    }

    fn load_module(&mut self, referrer: &str, specifier: &str) -> Result<(String, String), String> {
        let candidate = if referrer.is_empty() {
            PathBuf::from(specifier)
        } else if let Some(parent) = Path::new(referrer).parent() {
            parent.join(specifier)
        } else {
            PathBuf::from(specifier)
        };
        let canonical = fs::canonicalize(&candidate)
            .map_err(|e| format!("module resolve failed ({specifier} from {referrer}): {e}"))?;
        let source = fs::read_to_string(&canonical)
            .map_err(|e| format!("module read failed ({}): {e}", canonical.display()))?;
        Ok((canonical.to_string_lossy().into_owned(), source))
    }
}

fn native_gc(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    rt.collect_garbage();
    Ok(JsValue::UNDEFINED)
}

fn native_create_realm(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let new_realm = rt.create_realm();
    let obj_proto = rt.realms[new_realm.0 as usize].object_proto;
    let g = rt.realms[new_realm.0 as usize].global_object;
    let wrapper = rt.heap.alloc_object(Some(obj_proto));
    let global_atom = rt.intern("global");
    rt.heap
        .set_own_property(wrapper, global_atom, JsValue::from_object(g));
    Ok(JsValue::from_object(wrapper))
}

fn native_done(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let called_atom = rt.intern("__test262_done_called");
    let err_atom = rt.intern("__test262_done_error");
    rt.set_global(realm, called_atom, JsValue::TRUE);
    if let Some(&err) = args.first() {
        if !err.is_undefined() {
            rt.set_global(realm, err_atom, err);
        }
    }
    Ok(JsValue::UNDEFINED)
}

fn install_dollar_262(rt: &mut Runtime, realm: RealmId) {
    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    let global_obj = rt.realms[realm.0 as usize].global_object;
    let d262 = rt.heap.alloc_object(Some(obj_proto));
    rt.define_method(d262, "gc", native_gc);
    rt.define_method(d262, "createRealm", native_create_realm);
    let global_atom = rt.intern("global");
    rt.heap
        .set_own_property(d262, global_atom, JsValue::from_object(global_obj));
    rt.set_global_str(realm, "$262", JsValue::from_object(d262));
    rt.define_global_fn(realm, "$DONE", native_done);
}

fn format_thrown_value(rt: &Runtime, v: JsValue) -> String {
    if let Some(obj_id) = v.as_object() {
        let rec = rt.heap.objects.get(obj_id.0);
        let is_error_exotic = rec.exotic != js_vm::ObjectRecord::NO_EXOTIC
            && matches!(
                rt.heap.exotics.get(rec.exotic),
                js_vm::heap::ExoticData::Error { .. }
            );
        if is_error_exotic {
            return rt.format_value(v);
        }
        if let (Some(name_atom), Some(message_atom)) =
            (rt.atoms.lookup("name"), rt.atoms.lookup("message"))
        {
            let name = rt.heap.get_property(obj_id, name_atom);
            let message = rt.heap.get_property(obj_id, message_atom);
            if !name.is_undefined() || !message.is_undefined() {
                let name_s = if name.is_undefined() {
                    "Error".to_string()
                } else {
                    rt.format_value(name)
                };
                let msg_s = if message.is_undefined() {
                    String::new()
                } else {
                    rt.format_value(message)
                };
                if msg_s.is_empty() {
                    return name_s;
                }
                return format!("{name_s}: {msg_s}");
            }
        }
    }
    rt.format_value(v)
}

fn format_vm_error_detail(rt: &Runtime, err: &VmError) -> String {
    match err {
        VmError::Throw(v) => format_thrown_value(rt, *v),
        _ => err.to_string(),
    }
}

fn extract_error_name(rt: &Runtime, err: &VmError) -> String {
    match err {
        VmError::SyntaxError(_) => "SyntaxError".into(),
        VmError::TypeError(_) => "TypeError".into(),
        VmError::ReferenceError(_) => "ReferenceError".into(),
        VmError::RangeError(_) => "RangeError".into(),
        VmError::UriError(_) => "URIError".into(),
        VmError::EvalError(_) => "EvalError".into(),
        VmError::RuntimeError(_) => "Error".into(),
        VmError::Interrupted => "Interrupted".into(),
        VmError::OutOfMemory => "OutOfMemory".into(),
        VmError::Throw(v) => {
            if let Some(obj_id) = v.as_object() {
                let rec = rt.heap.objects.get(obj_id.0);
                if rec.exotic != js_vm::ObjectRecord::NO_EXOTIC {
                    if let js_vm::heap::ExoticData::Error { name } = rt.heap.exotics.get(rec.exotic)
                    {
                        return rt.atoms.get(*name).to_string();
                    }
                }
                if let Some(name_atom) = rt.atoms.lookup("name") {
                    let nv = rt.heap.get_property(obj_id, name_atom);
                    if !nv.is_undefined() {
                        return rt.format_value(nv);
                    }
                }
            }
            rt.format_value(*v)
        }
    }
}

fn resolve_harness_dir(test_path: &Path, config: &RunConfig) -> Option<PathBuf> {
    if let Some(ref d) = config.harness_dir {
        if d.is_dir() {
            return Some(d.clone());
        }
    }
    let mut cur = test_path.parent();
    while let Some(dir) = cur {
        let candidate = dir.join("harness");
        if candidate.is_dir() {
            return Some(candidate);
        }
        cur = dir.parent();
    }
    None
}

fn run_single_inner(path: &Path, config: &RunConfig) -> (Outcome, Vec<String>) {
    let source = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => return (Outcome::Failed(format!("read error: {e}")), Vec::new()),
    };
    let meta = parse_frontmatter(&source);
    let features = meta.features.clone();

    for feat in &meta.features {
        if config.skip_features.iter().any(|s| s == feat) {
            return (Outcome::Skipped(format!("feature:{feat}")), features);
        }
    }

    let mut rt = Runtime::new(Box::new(Test262Hooks));
    rt.set_max_fuel(config.max_fuel);
    let realm = rt.default_realm();
    install_dollar_262(&mut rt, realm);

    let is_raw = meta.has_flag("raw");
    let is_async = meta.has_flag("async");
    let is_module = meta.has_flag("module");
    let only_strict = meta.has_flag("onlyStrict");

    if !is_raw {
        let harness_dir = resolve_harness_dir(path, config);
        if let Some(ref hdir) = harness_dir {
            for default_inc in ["sta.js", "assert.js"] {
                let p = hdir.join(default_inc);
                if p.is_file() {
                    if let Ok(code) = fs::read_to_string(&p) {
                        if let Err(e) = rt.eval_script(realm, &code, false) {
                            return (
                                Outcome::Failed(format!(
                                    "harness {default_inc} failed: {}",
                                    format_vm_error_detail(&rt, &e)
                                )),
                                features,
                            );
                        }
                    }
                }
            }
            for inc in &meta.includes {
                let p = hdir.join(inc);
                if p.is_file() {
                    if let Ok(code) = fs::read_to_string(&p) {
                        if let Err(e) = rt.eval_script(realm, &code, false) {
                            return (
                                Outcome::Failed(format!(
                                    "include {inc} failed: {}",
                                    format_vm_error_detail(&rt, &e)
                                )),
                                features,
                            );
                        }
                    }
                } else {
                    return (Outcome::Skipped(format!("missing include:{inc}")), features);
                }
            }
        } else {
            if let Err(e) = rt.eval_script(realm, BUILTIN_PRELUDE, false) {
                return (
                    Outcome::Failed(format!(
                        "builtin prelude failed: {}",
                        format_vm_error_detail(&rt, &e)
                    )),
                    features,
                );
            }
            if !meta.includes.is_empty() {
                return (
                    Outcome::Skipped(format!("missing harness dir for {:?}", meta.includes)),
                    features,
                );
            }
        }
    }

    let exec_source = if only_strict && !is_module && !is_raw {
        format!("\"use strict\";\n{source}")
    } else {
        source.clone()
    };

    let result = if is_module {
        let canonical = fs::canonicalize(path)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| path.to_string_lossy().into_owned());
        rt.eval_module(realm, "", &canonical, Some(&exec_source), false)
            .and_then(|_| rt.drain_microtasks(realm).map(|_| JsValue::UNDEFINED))
            .and_then(|_| {
                rt.eval_module(realm, "", &canonical, None, false)
                    .map(|_| JsValue::UNDEFINED)
            })
    } else {
        rt.eval_script(realm, &exec_source, false)
            .and_then(|v| rt.drain_microtasks(realm).map(|_| v))
    };

    let outcome = match (&meta.negative, result) {
        (None, Ok(_)) => {
            if is_async {
                let called = rt.get_global_str(realm, "__test262_done_called");
                let err_val = rt.get_global_str(realm, "__test262_done_error");
                if !called.as_bool().unwrap_or(false) {
                    Outcome::Failed("async test did not call $DONE".into())
                } else if !err_val.is_undefined() {
                    Outcome::Failed(format!(
                        "$DONE error: {}",
                        format_thrown_value(&rt, err_val)
                    ))
                } else {
                    Outcome::Passed
                }
            } else {
                Outcome::Passed
            }
        }
        (None, Err(VmError::Interrupted)) => Outcome::TimedOut,
        (None, Err(e)) => match &e {
            VmError::Throw(v) => Outcome::Failed(format_thrown_value(&rt, *v)),
            _ => Outcome::Failed(format!("{}: {e}", extract_error_name(&rt, &e))),
        },
        (Some(neg), Ok(_)) => Outcome::Failed(format!(
            "expected {:?} {}, but succeeded",
            neg.phase, neg.error_type
        )),
        (Some(_), Err(VmError::Interrupted)) => Outcome::TimedOut,
        (Some(neg), Err(e)) => {
            let actual_name = extract_error_name(&rt, &e);
            if actual_name == neg.error_type
                || (neg.phase == NegativePhase::Parse && matches!(e, VmError::SyntaxError(_)))
            {
                Outcome::Passed
            } else {
                let detail = match &e {
                    VmError::Throw(v) => format_thrown_value(&rt, *v),
                    _ => format!("{} ({e})", actual_name),
                };
                Outcome::Failed(format!(
                    "expected {} ({:?}), got {}",
                    neg.error_type, neg.phase, detail
                ))
            }
        }
    };
    (outcome, features)
}

pub fn run_single_test(path: &Path, config: &RunConfig) -> TestResult {
    let display_path = path.to_string_lossy().into_owned();
    let caught = catch_unwind(AssertUnwindSafe(|| run_single_inner(path, config)));
    match caught {
        Ok((outcome, features)) => TestResult {
            path: display_path,
            outcome,
            features,
        },
        Err(payload) => {
            let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "unknown panic".to_string()
            };
            TestResult {
                path: display_path,
                outcome: Outcome::Crashed(msg),
                features: Vec::new(),
            }
        }
    }
}

pub fn collect_test_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_recursive(root, &mut out);
    out.sort();
    out
}

fn collect_recursive(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_file() {
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if name.ends_with(".js") && !name.ends_with("_FIXTURE.js") {
            out.push(path.to_path_buf());
        }
        return;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        collect_recursive(&entry.path(), out);
    }
}

pub fn run_suite(root: &Path, config: &RunConfig) -> SuiteReport {
    let mut files = collect_test_files(root);
    if let Some(ref flt) = config.filter {
        files.retain(|p| p.to_string_lossy().contains(flt));
    }
    if let Some(limit) = config.limit {
        files.truncate(limit);
    }

    let mut report = SuiteReport::default();
    for file in files {
        let res = run_single_test(&file, config);
        report.total += 1;

        let dir_key = file
            .strip_prefix(root)
            .ok()
            .and_then(|rel| rel.parent())
            .map(|p| {
                let s = p.to_string_lossy();
                if s.is_empty() {
                    ".".to_string()
                } else {
                    s.into_owned()
                }
            })
            .unwrap_or_else(|| ".".to_string());

        match &res.outcome {
            Outcome::Passed => {
                report.passed += 1;
                let ds = report.by_dir.entry(dir_key).or_default();
                ds.passed += 1;
                ds.total += 1;
            }
            Outcome::Skipped(_) => {
                report.skipped += 1;
            }
            Outcome::Failed(msg) => {
                report.failed += 1;
                report.by_dir.entry(dir_key).or_default().total += 1;
                for f in &res.features {
                    *report.failing_features.entry(f.clone()).or_insert(0) += 1;
                }
                if report.sample_failures.len() < 20 {
                    report.sample_failures.push((res.path.clone(), msg.clone()));
                }
            }
            Outcome::TimedOut => {
                report.timed_out += 1;
                report.by_dir.entry(dir_key).or_default().total += 1;
                for f in &res.features {
                    *report.failing_features.entry(f.clone()).or_insert(0) += 1;
                }
            }
            Outcome::Crashed(msg) => {
                report.crashed += 1;
                report.by_dir.entry(dir_key).or_default().total += 1;
                if report.sample_failures.len() < 20 {
                    report
                        .sample_failures
                        .push((res.path.clone(), format!("PANIC: {msg}")));
                }
            }
        }
    }
    report
}

pub fn format_report_text(report: &SuiteReport) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "Test262 Summary: total={} passed={} failed={} skipped={} timed_out={} crashed={} pass_rate={:.2}%\n",
        report.total,
        report.passed,
        report.failed,
        report.skipped,
        report.timed_out,
        report.crashed,
        report.pass_rate()
    ));

    if !report.by_dir.is_empty() {
        out.push_str("\nBy directory:\n");
        for (dir, st) in &report.by_dir {
            let pct = if st.total == 0 {
                0.0
            } else {
                (st.passed as f64 / st.total as f64) * 100.0
            };
            out.push_str(&format!(
                "  {dir:<40} {}/{} ({pct:.1}%)\n",
                st.passed, st.total
            ));
        }
    }

    if !report.failing_features.is_empty() {
        let mut feats: Vec<_> = report.failing_features.iter().collect();
        feats.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
        out.push_str("\nTop failing features:\n");
        for (name, count) in feats.into_iter().take(15) {
            out.push_str(&format!("  {name:<30} {count}\n"));
        }
    }

    if !report.sample_failures.is_empty() {
        out.push_str("\nSample failures:\n");
        for (path, msg) in &report.sample_failures {
            out.push_str(&format!("  - {path}: {msg}\n"));
        }
    }
    out
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn format_report_json(report: &SuiteReport) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!("  \"total\": {},\n", report.total));
    out.push_str(&format!("  \"passed\": {},\n", report.passed));
    out.push_str(&format!("  \"failed\": {},\n", report.failed));
    out.push_str(&format!("  \"skipped\": {},\n", report.skipped));
    out.push_str(&format!("  \"timed_out\": {},\n", report.timed_out));
    out.push_str(&format!("  \"crashed\": {},\n", report.crashed));
    out.push_str(&format!("  \"pass_rate\": {:.4},\n", report.pass_rate()));
    out.push_str("  \"sample_failures\": [");
    for (i, (path, msg)) in report.sample_failures.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&format!(
            "{{\"path\": {}, \"error\": {}}}",
            json_escape(path),
            json_escape(msg)
        ));
    }
    out.push_str("]\n}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("js_test262_{tag}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_inline_and_block_frontmatter() {
        let src = r#"/*---
description: sample test
flags: [onlyStrict, async]
includes:
  - compareArray.js
  - propertyHelper.js
features: [BigInt, Proxy]
negative:
  phase: runtime
  type: TypeError
---*/
assert(true);
"#;
        let meta = parse_frontmatter(src);
        assert_eq!(meta.flags, vec!["onlyStrict", "async"]);
        assert_eq!(meta.includes, vec!["compareArray.js", "propertyHelper.js"]);
        assert_eq!(meta.features, vec!["BigInt", "Proxy"]);
        assert_eq!(
            meta.negative,
            Some(NegativeSpec {
                phase: NegativePhase::Runtime,
                error_type: "TypeError".into(),
            })
        );
    }

    #[test]
    fn runs_positive_negative_async_and_module_tests() {
        let dir = make_temp_dir("suite");

        fs::write(
            dir.join("pass.js"),
            r#"/*---
flags: [onlyStrict]
---*/
assert.sameValue(2 + 2, 4);
assert.sameValue(NaN, NaN);
"#,
        )
        .unwrap();

        fs::write(
            dir.join("neg_parse.js"),
            r#"/*---
negative:
  phase: parse
  type: SyntaxError
---*/
const = ;
"#,
        )
        .unwrap();

        fs::write(
            dir.join("neg_runtime.js"),
            r#"/*---
negative:
  phase: runtime
  type: TypeError
---*/
const x = null;
x.prop;
"#,
        )
        .unwrap();

        fs::write(
            dir.join("async_ok.js"),
            r#"/*---
flags: [async]
---*/
Promise.resolve(42).then((v) => {
    assert.sameValue(v, 42);
    $DONE();
});
"#,
        )
        .unwrap();

        fs::write(dir.join("helper_FIXTURE.js"), "export const answer = 42;\n").unwrap();

        fs::write(
            dir.join("mod_ok.js"),
            r#"/*---
flags: [module]
---*/
import { answer } from "./helper_FIXTURE.js";
assert.sameValue(answer, 42);
"#,
        )
        .unwrap();

        let report = run_suite(&dir, &RunConfig::default());
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(report.total, 5, "fixtures must be skipped: {report:?}");
        assert_eq!(report.passed, 5, "{}", format_report_text(&report));
        assert_eq!(report.failed, 0);
        assert_eq!(report.crashed, 0);
    }

    #[test]
    fn exit_code_success_skipped_and_zero_tests_are_zero() {
        let empty = SuiteReport::default();
        assert_eq!(empty.exit_code(), 0);

        let skipped_only = SuiteReport {
            total: 2,
            skipped: 2,
            ..SuiteReport::default()
        };
        assert_eq!(skipped_only.exit_code(), 0);

        let passed = SuiteReport {
            total: 3,
            passed: 3,
            ..SuiteReport::default()
        };
        assert_eq!(passed.exit_code(), 0);
    }

    #[test]
    fn exit_code_is_nonzero_for_failed_crashed_and_timed_out() {
        let failed = SuiteReport {
            total: 1,
            failed: 1,
            ..SuiteReport::default()
        };
        assert_eq!(failed.exit_code(), 1);

        let crashed = SuiteReport {
            total: 1,
            crashed: 1,
            ..SuiteReport::default()
        };
        assert_eq!(crashed.exit_code(), 1);

        let timed_out = SuiteReport {
            total: 1,
            timed_out: 1,
            ..SuiteReport::default()
        };
        assert_eq!(timed_out.exit_code(), 1);

        let mixed = SuiteReport {
            total: 4,
            passed: 1,
            skipped: 1,
            failed: 1,
            timed_out: 1,
            ..SuiteReport::default()
        };
        assert_eq!(mixed.exit_code(), 1);
    }

    #[test]
    fn failure_messages_format_thrown_errors() {
        let dir = make_temp_dir("failure_format");
        fs::write(dir.join("throw_error.js"), "throw new Error(\"boom\");\n").unwrap();
        fs::write(dir.join("assert_fail.js"), "assert.sameValue(1, 2);\n").unwrap();
        fs::write(
            dir.join("neg_wrong.js"),
            r#"/*---
negative:
  phase: runtime
  type: TypeError
---*/
throw new RangeError("bad range");
"#,
        )
        .unwrap();

        let report = run_suite(&dir, &RunConfig::default());
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(report.failed, 3, "{}", format_report_text(&report));
        let message_for = |suffix: &str| -> String {
            report
                .sample_failures
                .iter()
                .find(|(path, _)| path.ends_with(suffix))
                .map(|(_, msg)| msg.clone())
                .unwrap_or_else(|| panic!("missing failure for {suffix}"))
        };

        let error_message = message_for("throw_error.js");
        assert!(error_message.contains("Error: boom"), "{error_message}");
        assert!(!error_message.contains("Uncaught"), "{error_message}");
        assert!(!error_message.contains("Error: Error:"), "{error_message}");

        let assert_message = message_for("assert_fail.js");
        assert!(assert_message.contains("Test262Error:"), "{assert_message}");
        assert!(
            !assert_message.contains("[object Object]"),
            "{assert_message}"
        );
        assert!(!assert_message.contains("Uncaught"), "{assert_message}");

        let negative_message = message_for("neg_wrong.js");
        assert!(
            negative_message.contains("expected TypeError"),
            "{negative_message}"
        );
        assert!(
            negative_message.contains("RangeError: bad range"),
            "{negative_message}"
        );
        assert!(!negative_message.contains("Uncaught"), "{negative_message}");
    }
}
