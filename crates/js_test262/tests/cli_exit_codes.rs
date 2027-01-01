use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "js_test262_cli_{tag}_{}_{}_{}",
        std::process::id(),
        nanos,
        id
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_js_test262"))
        .args(args)
        .output()
        .expect("failed to execute js_test262")
}

fn write_case(dir: &Path, name: &str, source: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, source).unwrap();
    path
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn passing_case_exits_zero() {
    let dir = temp_dir("pass");
    let case = write_case(
        &dir,
        "pass.js",
        "/*---\ndescription: passing case\n---*/\nassert.sameValue(1, 1);\n",
    );

    let output = run_cli(&[case.to_str().unwrap()]);
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        stdout_of(&output).contains("passed=1"),
        "{}",
        stdout_of(&output)
    );
}

#[test]
fn failing_case_exits_one() {
    let dir = temp_dir("fail");
    let case = write_case(
        &dir,
        "fail.js",
        "/*---\ndescription: failing case\n---*/\nassert.sameValue(1, 2);\n",
    );

    let output = run_cli(&[case.to_str().unwrap()]);
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stdout_of(&output).contains("failed=1"),
        "{}",
        stdout_of(&output)
    );
}

#[test]
fn timeout_case_exits_one() {
    let dir = temp_dir("timeout");
    let case = write_case(
        &dir,
        "timeout.js",
        "/*---\ndescription: timeout case\n---*/\nwhile (true) {}\n",
    );

    let output = run_cli(&[case.to_str().unwrap(), "--max-fuel", "1000"]);
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stdout_of(&output).contains("timed_out=1"),
        "{}",
        stdout_of(&output)
    );
}

#[test]
fn skipped_case_exits_zero() {
    let dir = temp_dir("skip");
    let case = write_case(
        &dir,
        "skip.js",
        "/*---\ndescription: skipped case\nincludes: [missing.js]\n---*/\nassert(true);\n",
    );

    let output = run_cli(&[case.to_str().unwrap()]);
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        stdout_of(&output).contains("skipped=1"),
        "{}",
        stdout_of(&output)
    );
}

#[test]
fn nonexistent_path_exits_one() {
    let dir = temp_dir("missing");
    let missing = dir.join("does-not-exist.js");

    let output = run_cli(&[missing.to_str().unwrap()]);
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

#[test]
fn unknown_option_and_no_target_exit_two() {
    let unknown = run_cli(&["--definitely-unknown"]);
    assert_eq!(unknown.status.code(), Some(2), "{unknown:?}");

    let no_target = run_cli(&[]);
    assert_eq!(no_target.status.code(), Some(2), "{no_target:?}");
}

#[test]
fn help_exits_zero_and_prints_usage() {
    let output = run_cli(&["--help"]);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        stdout_of(&output).contains("Usage"),
        "{}",
        stdout_of(&output)
    );
}

#[test]
fn failing_dir_with_json_writes_report_and_exits_one() {
    let dir = temp_dir("json");
    write_case(
        &dir,
        "fail.js",
        "/*---\ndescription: failing case\n---*/\nassert.sameValue(1, 2);\n",
    );
    let json_path = dir.join("report.json");

    let output = run_cli(&[dir.to_str().unwrap(), "--json", json_path.to_str().unwrap()]);

    let json_exists = json_path.exists();
    let json = fs::read_to_string(&json_path).unwrap_or_default();
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(json_exists, "JSON report was not written");
    assert!(json.contains("\"failed\": 1"), "{json}");
}
