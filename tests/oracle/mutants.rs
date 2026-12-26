use std::collections::BTreeSet;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::json;

use crate::project::{Project, Report};

fn named<'r>(results: &[(&str, &'r str)]) -> Vec<(String, &'r str)> {
    let owned = results.iter();
    owned.map(|&(name, result)| (name.into(), result)).collect()
}

#[test]
fn each_mutant_gets_the_result_of_each_test_file_that_imports_its_module() {
    let Some(project) = Project::new() else {
        return;
    };
    let before = project.state();
    let survivor = project.mutant("src/limits.ts", "value > 10", "value >= 10");
    let killed = project.mutant("src/limits.ts", "value > 10", "true");
    let partly_killed = project.mutant("src/limits.ts", "value > 10", "false");
    let not_loaded = project.mutant("src/table.ts", "[1, 2]", "[]");
    let numbers = [&survivor, &killed, &partly_killed, &not_loaded].map(String::as_str);
    let report = project.report(&["--mutants", &numbers.join(","), "--jobs", "1"]);

    assert_eq!(
        report.results(&survivor),
        named(&[("limits.spec.ts", "pass"), ("package.spec.ts", "pass")])
    );
    assert_eq!(
        report.results(&killed),
        named(&[("limits.spec.ts", "fail"), ("package.spec.ts", "fail")])
    );
    assert_eq!(
        report.runs(&killed)["limits.spec.ts"]["failedTests"],
        json!(["limits accepts (11+)? but not 1", "limits repeated"])
    );
    assert_eq!(
        report.results(&partly_killed),
        named(&[("limits.spec.ts", "fail"), ("package.spec.ts", "pass")])
    );
    assert_eq!(
        report.results(&not_loaded),
        named(&[("leftover.spec.ts", "fail"), ("table.spec.ts", "fail")])
    );
    let run = report.runs(&not_loaded)["table.spec.ts"];
    assert_eq!(run["cause"], "fileNotLoaded");
    assert_eq!(run["message"], "the table is not full");
    assert_eq!(project.state(), before);
}

#[test]
fn an_endless_loop_gives_no_result_only_in_the_file_that_runs_it() {
    let Some(project) = Project::new() else {
        return;
    };
    let endless = project.mutant("src/count.ts", "index++", "index--");
    let report = project.report(&["--mutants", &endless, "--limit", "15"]);
    assert_eq!(
        report.results(&endless),
        named(&[("count.spec.ts", "noResult"), ("package.spec.ts", "pass")])
    );
}

#[test]
fn a_mutant_reaches_a_test_file_through_a_linked_workspace_package() {
    let Some(project) = Project::new() else {
        return;
    };
    let mutate = ["--mutate", "packages/**"];
    let report = project.report(&[&mutate[..], &["--mutants", "1"]].concat());
    assert_eq!(
        report.0["mutants"][0]["module"],
        json!(project.root().join("packages/linked/index.ts"))
    );
    assert_eq!(report.results("1"), named(&[("linked.spec.ts", "fail")]));
}

#[test]
fn a_sample_depends_only_on_its_seed() {
    let Some(project) = Project::new() else {
        return;
    };
    let sample = |seed: &str| {
        let glob = ["--mutate", "src/{limits,table}.ts"];
        let options = ["--sample", "3", "--seed", seed];
        let report = project.report(&[&glob[..], &options].concat());
        let mutants = report.0["mutants"].as_array().unwrap();
        mutants
            .iter()
            .map(|mutant| mutant["id"].as_u64().unwrap())
            .collect::<BTreeSet<_>>()
    };
    let first = sample("7");
    assert_eq!(first.len(), 3);
    assert_eq!(first, sample("7"));
    assert_ne!(first, sample("8"));
}

#[test]
fn an_interrupted_run_keeps_each_finished_mutant() {
    let Some(project) = Project::new() else {
        return;
    };
    let killed = project.mutant("src/limits.ts", "value > 10", "true");
    let endless = project.mutant("src/count.ts", "index++", "index--");
    let numbers = format!("{killed},{endless}");
    let options = ["--mutants", &numbers, "--jobs", "2", "--limit", "600"];
    let (mut command, out) = project.oracle_command(&options);
    let mut oracle = command.stderr(Stdio::null()).spawn().unwrap();
    while !out.exists() || Report::read(&out).0["mutants"] == json!([]) {
        assert!(oracle.try_wait().unwrap().is_none(), "the oracle stopped");
        thread::sleep(Duration::from_millis(100));
    }
    let interrupt = Command::new("kill").arg(oracle.id().to_string()).status();
    assert!(interrupt.unwrap().success());
    assert!(!oracle.wait().unwrap().success());
    let report = Report::read(&out);
    std::fs::remove_file(out).unwrap();
    assert_eq!(report.0["mutants"].as_array().unwrap().len(), 1);
    assert_eq!(report.results(&killed)[0].1, "fail");
}
