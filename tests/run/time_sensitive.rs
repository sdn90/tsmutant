use std::fs;

use serde_json::Value;

use crate::project::{FinishedRun, Project, corpus};

const READS_A_CLOCK: &str = "Date.now();";
const READS_NO_CLOCK: &str = "";

fn assert_run_of_one_mutant(
    clock_read: &str,
    failing_runs: usize,
    status: &str,
    confirmations: &[bool],
    summary: &str,
) {
    let Some(corpus) = corpus() else { return };
    let project = Project::with_dependencies_of(&corpus);
    project.write("package.json", r#"{ "type": "module" }"#);
    project.write("src/title.ts", "export const title = 'a';");
    let runs = project.path("runs.txt");
    let spec = format!(
        "import {{ appendFileSync, readFileSync }} from 'node:fs';
         import {{ expect, it }} from 'vitest';
         import {{ title }} from './title';
         it('fails in its first runs with a mutant', () => {{
           {clock_read}
           if (title === 'a') return;
           appendFileSync({runs:?}, 'x');
           expect(readFileSync({runs:?}, 'utf8').length).toBeGreaterThan({failing_runs});
         }});"
    );
    project.write("src/title.spec.ts", &spec);
    let trace = project.path("trace.jsonl");
    let options = ["--jobs", "1", "--trace", trace.to_str().unwrap()];
    let FinishedRun { report, output } = project.run(&options);

    let mutants = &report.files["src/title.ts"].mutants;
    let statuses: Vec<_> = mutants.iter().map(|mutant| &mutant.status).collect();
    assert_eq!(statuses, [status], "{output}");
    let traced: Vec<bool> = fs::read_to_string(trace)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .map(|run| run["isConfirmation"].as_bool().unwrap())
        .collect();
    assert_eq!(traced, confirmations);
    let executed = fs::read_to_string(runs).unwrap().len();
    assert_eq!(executed, confirmations.len());
    assert!(output.contains(summary), "{output}");
}

#[test]
fn a_failure_of_a_time_sensitive_test_that_does_not_repeat_is_no_kill() {
    assert_run_of_one_mutant(
        READS_A_CLOCK,
        1,
        "Survived",
        &[false, true],
        "1 suspect failures, which can depend on processor time, ran one more time. 1 did not repeat",
    );
}

#[test]
fn a_failure_of_a_time_sensitive_test_that_repeats_kills_after_two_runs() {
    assert_run_of_one_mutant(
        READS_A_CLOCK,
        usize::MAX,
        "Killed",
        &[false, true],
        "1 suspect failures, which can depend on processor time, ran one more time. 0 did not repeat",
    );
}

#[test]
fn a_failure_of_a_test_that_reads_no_clock_kills_at_once() {
    assert_run_of_one_mutant(READS_NO_CLOCK, 1, "Killed", &[false], "0 suspect failures");
}
