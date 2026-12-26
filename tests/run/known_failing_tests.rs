use crate::project::{FinishedRun, Project, corpus};
use crate::report::Witness;

const PACKAGE: (&str, &str) = ("package.json", r#"{ "type": "module" }"#);
const SPEC: &str = "src/person.spec.ts";
const NOT_CHECKED: &str = "not checked: the test file src/person.spec.ts has tests that fail without a mutant: \"reads function text\"";

fn run(files: &[(&str, &str)]) -> Option<FinishedRun> {
    let project = Project::with_dependencies_of(&corpus()?);
    for (name, text) in files {
        project.write(name, text);
    }
    Some(project.run(&["--jobs", "1", "--run-loop", "fast"]))
}

#[test]
fn a_known_failing_test_gives_no_verdict_and_the_other_tests_still_kill() {
    let Some(FinishedRun { report, output }) = run(&[
        PACKAGE,
        (
            "src/person.ts",
            "export const isAdult = (age: number) => age >= 18;
             export const title = () => 'person';
             export const isClosed = (count: number) => count > 0;
             export const unused = (age: number) => age < 3;",
        ),
        (
            SPEC,
            "import { expect, it } from 'vitest';
             import { isAdult, isClosed, title } from './person';
             it('has a title', () => { expect(title()).toBeTypeOf('string'); });
             it('reads function text', () => {
               const branch = (positive: boolean) => {
                 if (positive) {
                   return 1;
                 }
                 return -1;
               };
               expect(title()).toBe('person');
               if (isClosed(0)) return;
               expect(branch.toString()).toContain('};');
             });
             it('knows an adult', () => { expect(isAdult(18)).toBe(true); });",
        ),
    ]) else {
        return;
    };
    let mutant = |mutator: &str, replacement: &str| {
        let mutant = report.mutant("src/person.ts", mutator, replacement);
        let reason = mutant.status_reason.as_deref().unwrap_or_default();
        (mutant, reason)
    };

    let (killed, _) = mutant("EqualityOperator", "age > 18");
    assert_eq!(killed.status, "Killed");
    assert_eq!(
        report.killers(killed),
        ["src/person.spec.ts > knows an adult"]
    );

    let undetected = mutant("EqualityOperator", "age <= 3");
    let breaks_the_known_failing_test_further = mutant("StringLiteral", "\"\"");
    let makes_the_known_failing_test_pass = mutant("EqualityOperator", "count >= 0");
    for (mutant, reason) in [
        undetected,
        breaks_the_known_failing_test_further,
        makes_the_known_failing_test_pass,
    ] {
        assert_eq!(mutant.status, "Ignored", "{}: {reason}", mutant.replacement);
        assert_eq!(reason, NOT_CHECKED);
    }
    let not_covered = breaks_the_known_failing_test_further.0;
    assert_eq!(report.covering_tests(not_covered).len(), 2);

    let known = &report.config["knownFailingTests"][SPEC]["reads function text"];
    let message = known.as_str().unwrap();
    assert!(message.contains("to contain '};'"), "{message}");
    let excluded = report.config["excludedTestFiles"].as_object().unwrap();
    assert!(excluded.is_empty(), "{excluded:?}");
    let line = "1 test files are kept with known failing tests. The verdicts ignore the results of these tests\n  src/person.spec.ts: the test \"reads function text\" fails without a mutant: AssertionError: expected";
    assert!(output.contains(line), "{output}");
    assert!(!output.contains("are excluded"), "{output}");
}

#[test]
fn a_known_failing_test_still_runs_before_the_tests_that_need_its_side_effect() {
    let Some(FinishedRun { report, .. }) = run(&[
        PACKAGE,
        (
            "src/person.ts",
            "export const label = (name: string) => 'item ' + name;",
        ),
        (
            SPEC,
            "import { expect, it } from 'vitest';
             import { label } from './person';
             let isOpen = false;
             it('does nothing', () => {});
             it('reads function text', () => {
               isOpen = true;
               expect(String(() => 1)).toBe('other text');
             });
             it('labels after it opens', () => {
               expect(isOpen).toBe(true);
               expect(label('a')).toBeTypeOf('string');
             });",
        ),
    ]) else {
        return;
    };
    let harmless = report.mutant("src/person.ts", "StringLiteral", "\"\"");
    assert_eq!(harmless.status, "Ignored", "{:?}", harmless.status_reason);
    assert_eq!(harmless.status_reason.as_deref(), Some(NOT_CHECKED));

    let harmful = report.files["src/person.ts"]
        .mutants
        .iter()
        .find(|mutant| mutant.mutator_name == "ArrowFunction")
        .unwrap();
    assert_eq!(harmful.status, "Killed");
    assert_eq!(
        report.killers(harmful),
        ["src/person.spec.ts > labels after it opens"]
    );
    let whole_file = Witness {
        test_file: SPEC.into(),
        selection: "whole".into(),
    };
    assert_eq!(harmful.witness, Some(whole_file));
}

#[test]
fn a_file_that_fails_in_a_hook_or_in_only_one_run_is_excluded() {
    let spec = |setup: &str, body: &str| {
        format!(
            "import {{ afterEach, beforeAll, beforeEach, expect, it }} from 'vitest';
             import {{ title }} from './person';
             {setup}
             it('has a title', () => {{ {body} expect(title()).toBe('person'); }});"
        )
    };
    let fails = "throw new Error('red');";
    let hook = |name: &str| spec(&format!("{name}(() => {{ {fails} }});"), "");
    let marker = tempfile::TempDir::new().unwrap();
    let only_first_run = spec(
        "",
        &format!(
            "const {{ mkdirSync }} = process.getBuiltinModule('node:fs'); mkdirSync({:?});",
            marker.path().join("second-run")
        ),
    );
    let Some(FinishedRun { report, output }) = run(&[
        PACKAGE,
        ("src/person.ts", "export const title = () => 'person';"),
        ("src/after-each.spec.ts", &hook("afterEach")),
        ("src/before-all.spec.ts", &hook("beforeAll")),
        ("src/before-each.spec.ts", &hook("beforeEach")),
        ("src/one-run.spec.ts", &only_first_run),
    ]) else {
        return;
    };
    for line in [
        "4 test files are excluded",
        "src/after-each.spec.ts: the test \"has a title\" fails outside its body without a mutant: Error: red",
        "src/before-all.spec.ts: the file fails without a mutant: Error: red",
        "src/before-each.spec.ts: the test \"has a title\" fails outside its body without a mutant: Error: red",
        "src/one-run.spec.ts: the test \"has a title\" fails in 1 of 2 runs without a mutant: Error: EEXIST",
    ] {
        assert!(output.contains(line), "{output}");
    }
    assert!(!output.contains("known failing tests."), "{output}");
    let mutants = &report.files["src/person.ts"].mutants;
    assert!(!mutants.is_empty());
    assert!(mutants.iter().all(|mutant| mutant.status == "Ignored"));
}
