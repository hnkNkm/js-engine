use std::path::PathBuf;

use js_test262::{format_report_text, run_suite, RunConfig};

#[test]
fn curated_test262_compliance_suite_passes() {
    let cases_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/cases");
    let report = run_suite(&cases_dir, &RunConfig::default());
    let summary = format_report_text(&report);
    assert_eq!(report.failed, 0, "Test262 failures:\n{summary}");
    assert_eq!(report.crashed, 0, "Test262 panics:\n{summary}");
    assert_eq!(report.timed_out, 0, "Test262 timeouts:\n{summary}");
    assert!(
        report.passed >= 189,
        "Expected at least 189 passing Test262 cases:\n{summary}"
    );
}
