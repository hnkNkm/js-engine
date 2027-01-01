use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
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
        "js_cli_test_{tag}_{}_{}_{}",
        std::process::id(),
        nanos,
        id
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_js_cli"))
        .args(args)
        .output()
        .expect("failed to execute js_cli")
}

fn run_cli_with_stdin(args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_js_cli"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn js_cli");
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().expect("failed to wait on js_cli")
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn eval_prints_result() {
    let output = run_cli(&["-e", "console.log(1 + 2)"]);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(stdout_of(&output), "3\n");
}

#[test]
fn syntax_error_exits_one() {
    let output = run_cli(&["-e", "const = ;"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr_of(&output).contains("SyntaxError"),
        "{}",
        stderr_of(&output)
    );
}

#[test]
fn thrown_error_exits_one() {
    let output = run_cli(&["-e", "throw new Error('boom')"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = stderr_of(&output);
    assert!(stderr.contains("Error: boom"), "{stderr}");
    assert!(stderr.contains("Uncaught Error: boom"), "{stderr}");
    assert!(!stderr.contains("Uncaught Object"), "{stderr}");
    assert!(!stderr.contains("Uncaught JsValue"), "{stderr}");
}

#[test]
fn thrown_string_exits_one() {
    let output = run_cli(&["-e", "throw 'boom'"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = stderr_of(&output);
    assert!(stderr.contains("Uncaught boom"), "{stderr}");
}

#[test]
fn module_thrown_error_exits_one() {
    let dir = temp_dir("module_error");
    let main = write_file(&dir, "main.mjs", "throw new Error('module-boom');\n");

    let output = run_cli(&["--module", main.to_str().unwrap()]);
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = stderr_of(&output);
    assert!(stderr.contains("Uncaught Error: module-boom"), "{stderr}");
}

#[test]
fn repl_reports_thrown_error() {
    let output = run_cli_with_stdin(&[], "throw new Error('repl-boom')\n");

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stderr = stderr_of(&output);
    assert!(stderr.contains("Uncaught Error: repl-boom"), "{stderr}");
}

#[test]
fn max_fuel_interruption_exits_one() {
    let output = run_cli(&["--max-fuel", "10", "-e", "while (true) {}"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr_of(&output).contains("execution interrupted"),
        "{}",
        stderr_of(&output)
    );
}

#[test]
fn invalid_arguments_exit_two() {
    let unknown = run_cli(&["--definitely-unknown"]);
    assert_eq!(unknown.status.code(), Some(2), "{unknown:?}");

    let missing_eval = run_cli(&["-e"]);
    assert_eq!(missing_eval.status.code(), Some(2), "{missing_eval:?}");

    let extra_path = run_cli(&["a.js", "b.js"]);
    assert_eq!(extra_path.status.code(), Some(2), "{extra_path:?}");
}

#[test]
fn nonexistent_file_exits_one() {
    let dir = temp_dir("missing");
    let missing = dir.join("does-not-exist.js");

    let output = run_cli(&[missing.to_str().unwrap()]);
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

#[test]
fn help_exits_zero_and_prints_usage() {
    let output = run_cli(&["--help"]);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        stdout_of(&output).contains("Usage: js_cli"),
        "{}",
        stdout_of(&output)
    );
}

#[test]
fn dump_bc_prints_disassembly() {
    let output = run_cli(&[
        "--dump-bc",
        "-e",
        "const add = (a, b) => a + b; add(20, 22)",
    ]);

    let stdout = stdout_of(&output);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(stdout.contains("== proto #"), "{stdout}");
    assert!(stdout.contains("ADD"), "{stdout}");
}

#[test]
fn gc_stats_prints_to_stderr() {
    let output = run_cli(&["--gc-stats", "-e", "1"]);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        stderr_of(&output).contains("[gc-stats]"),
        "{}",
        stderr_of(&output)
    );
}

#[test]
fn module_executes_relative_import() {
    let dir = temp_dir("module");
    write_file(
        &dir,
        "dep.mjs",
        "export const value = 42;\nexport const label = 'dep';\n",
    );
    let main = write_file(
        &dir,
        "main.mjs",
        "import { value, label } from './dep.mjs';\nconsole.log(label + ':' + value);\n",
    );

    let output = run_cli(&["--module", main.to_str().unwrap()]);
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(stdout_of(&output), "dep:42\n");
}

#[test]
fn repl_evaluates_piped_input() {
    let output = run_cli_with_stdin(&[], "1 + 2\n");

    let stdout = stdout_of(&output);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(stdout.contains("js> "), "{stdout}");
    assert!(stdout.contains("3\n"), "{stdout}");
}

fn write_file(dir: &Path, name: &str, contents: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, contents).unwrap();
    path
}
