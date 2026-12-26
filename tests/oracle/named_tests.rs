use serde_json::{Value, json};

use crate::project::{Project, Report};

fn run_named(project: &Project, requests: &Value) -> Report {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), requests.to_string()).unwrap();
    project.report(&["--named-tests", file.path().to_str().unwrap()])
}

#[test]
fn only_the_named_tests_decide_the_result() {
    let Some(project) = Project::new() else {
        return;
    };
    let mutant = project.mutant("src/limits.ts", "value > 10", "true");
    let run = |tests: &[&str]| {
        let number: u32 = mutant.parse().unwrap();
        let request = json!([{
            "mutant": number, "testFile": "src/limits.spec.ts", "tests": tests
        }]);
        run_named(&project, &request).runs(&mutant)["limits.spec.ts"].clone()
    };
    let passed = run(&["limits accepts (11+)?"]);
    assert_eq!(passed["result"], "pass");

    let failed = run(&["limits accepts (11+)?", "limits accepts (11+)? but not 1"]);
    assert_eq!(failed["result"], "fail");
    let failed_tests = json!(["limits accepts (11+)? but not 1"]);
    assert_eq!(failed["failedTests"], failed_tests);
    assert_eq!(failed["namedTests"]["shared"], json!([]));

    let repeated = run(&["limits repeated"]);
    assert_eq!(repeated["failedTests"], json!(["limits repeated"]));
    assert_eq!(repeated["namedTests"]["shared"], json!(["limits repeated"]));
}

#[test]
fn a_name_that_no_test_has_stops_the_oracle() {
    let Some(project) = Project::new() else {
        return;
    };
    let file = tempfile::NamedTempFile::new().unwrap();
    let request = json!([{ "mutant": 1, "testFile": "src/limits.spec.ts", "tests": ["limits"] }]);
    std::fs::write(file.path(), request.to_string()).unwrap();
    let error = project.oracle_error(&["--named-tests", file.path().to_str().unwrap()]);
    assert!(error.contains("did not run: limits"), "{error}");
}
