use std::fs;

use serde_json::Value;

use crate::project::{FinishedRun, Project, corpus};

fn trace_of(project: &Project) -> Vec<Value> {
    fs::read_to_string(project.path("trace.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn run_with_trace(project: &Project, jobs: &str) -> FinishedRun {
    let trace = project.path("trace.jsonl");
    project.run(&["--jobs", jobs, "--trace", trace.to_str().unwrap()])
}

#[test]
fn a_selection_that_fails_with_no_mutant_leaves_the_verdict_to_the_whole_file() {
    let Some(corpus) = corpus() else { return };
    let project = Project::with_dependencies_of(&corpus);
    project.write("package.json", r#"{ "type": "module" }"#);
    project.write(
        "src/label.ts",
        "export const label = (name: string) => 'item ' + name;",
    );
    let spec = "import { expect, it } from 'vitest';
         import { label } from './label';
         let isOpen = false;
         it('opens', () => { isOpen = true; });
         it('labels after it opens', () => {
           expect(isOpen).toBe(true);
           expect(label('a')).toBeTypeOf('string');
         });";
    project.write("src/label.spec.ts", spec);
    project.write("src/second.spec.ts", spec);
    let FinishedRun { report, output } = run_with_trace(&project, "1");

    let harmless = report.mutant("src/label.ts", "StringLiteral", "\"\"");
    assert_eq!(harmless.status, "Survived", "{:?}", harmless.status_reason);
    assert_eq!(
        report.covering_tests(harmless),
        [
            "src/label.spec.ts > labels after it opens",
            "src/second.spec.ts > labels after it opens"
        ]
    );

    let [harmful] = report.files["src/label.ts"]
        .mutants
        .iter()
        .filter(|mutant| mutant.mutator_name == "ArrowFunction")
        .collect::<Vec<_>>()[..]
    else {
        panic!("the arrow has one mutant")
    };
    let reason = harmful.status_reason.as_deref().unwrap();
    assert_eq!(harmful.status, "Killed");
    assert!(reason.contains("undefined"), "{reason}");

    let warning = "2 covering selections checked with no mutant, 2 not usable\n  src/label.spec.ts: 1 tests\n  src/second.spec.ts: 1 tests\n";
    assert!(output.contains(warning), "{output}");
}

#[test]
fn a_selection_that_passes_with_no_mutant_kills_and_is_checked_one_time() {
    let Some(corpus) = corpus() else { return };
    let project = Project::with_dependencies_of(&corpus);
    project.write("package.json", r#"{ "type": "module" }"#);
    project.write(
        "src/age.ts",
        "export const isAdult = (age: number) => age >= 18;
         export const isChild = (age: number) => age < 13;",
    );
    project.write(
        "src/age.spec.ts",
        "import { expect, it } from 'vitest';
         import { isAdult, isChild } from './age';
         it('knows an adult', () => {
           expect(isAdult(18)).toBe(true);
           expect(isAdult(17)).toBe(false);
         });
         it('knows a child', () => {
           expect(isChild(12)).toBe(true);
           expect(isChild(13)).toBe(false);
         });",
    );
    let FinishedRun { report, .. } = run_with_trace(&project, "3");

    let mutants = &report.files["src/age.ts"].mutants;
    assert!(mutants.len() >= 8);
    assert!(mutants.iter().all(|mutant| mutant.status == "Killed"));

    let trace = trace_of(&project);
    let (checks, mutant_runs): (Vec<_>, Vec<_>) =
        trace.iter().partition(|run| run["mutant"].is_null());
    assert_eq!(checks.len(), 2);
    assert_eq!(mutant_runs.len(), mutants.len());
    assert!(trace.iter().all(|run| run["selection"] == "covering"));
}
