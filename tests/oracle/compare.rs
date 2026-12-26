use std::fs;

use serde_json::{Value, json};

use crate::project::{Project, succeeded};

#[test]
fn a_run_agrees_with_the_oracle_until_one_verdict_is_wrong() {
    let Some(project) = Project::new() else {
        return;
    };
    let mutate = ["--mutate", "src/limits.ts"];
    let run = project.run_report(&mutate);
    let (mut command, oracle) = project.oracle_command(&[&mutate[..], &["--all"]].concat());
    succeeded(&command.output().unwrap());
    let agreed = project.compare(&run, &oracle, &mutate);
    assert!(agreed.contains("G1 holds"), "{agreed}");
    assert!(agreed.contains("G2 holds"), "{agreed}");
    assert!(!agreed.contains("DIFFERENCE"), "{agreed}");

    let mut report: Value = serde_json::from_slice(&fs::read(&run).unwrap()).unwrap();
    let tests = report["testFiles"]["src/limits.spec.ts"]["tests"].as_array();
    let test_ids: Vec<_> = tests.unwrap().iter().map(|test| &test["id"]).collect();
    let test_ids = json!(test_ids);
    let mutants = report["files"]["src/limits.ts"]["mutants"].as_array_mut();
    for mutant in mutants.unwrap() {
        if mutant["replacement"] == "value >= 10" {
            mutant["status"] = json!("Killed");
            mutant["coveredBy"] = test_ids.clone();
            mutant["witness"] = json!({ "testFile": "src/limits.spec.ts" });
        } else if mutant["replacement"] == "true" {
            mutant["status"] = json!("Survived");
        }
    }
    fs::write(&run, report.to_string()).unwrap();
    let wrong = project.compare(&run, &oracle, &mutate);
    for line in [
        "G1 DIFFERENCE: a test file fails\n  mutant",
        "src/limits.spec.ts: fail [\"limits accepts (11+)? but not 1\"",
        "G2 DIFFERENCE: all tests pass\n  mutant",
    ] {
        assert!(wrong.contains(line), "{wrong}");
    }
    for file in [run, oracle] {
        fs::remove_file(file).unwrap();
    }
}
