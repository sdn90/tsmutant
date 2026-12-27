use crate::project::{FinishedRun, Project, corpus};
use crate::report::Witness;

const FILES: [(&str, &str); 21] = [
    ("package.json", r#"{ "type": "module" }"#),
    (
        "vitest.config.ts",
        "export default { test: { exclude: ['src/excluded/**'] } };",
    ),
    (
        "src/age.ts",
        "export const isAdult = (age: number) => age >= 18;
         export const unused = (age: number) => age < 3;",
    ),
    (
        "src/age.spec.ts",
        "import { expect, it } from 'vitest';
         import { isAdult } from './age';
         it('accepts 30', () => { expect(isAdult(30)).toBe(true); });
         it('has a name', () => { expect(isAdult.name).toBe('isAdult'); });",
    ),
    (
        "src/greeting.ts",
        "export const greeting = (name: string) => 'hello ' + name;",
    ),
    (
        "src/greeting.spec.ts",
        "import { expect, it } from 'vitest';
         import { greeting } from './greeting';
         it('is a text', () => { expect(greeting('a')).toBeTypeOf('string'); });
         it('does nothing', () => {});",
    ),
    (
        "src/excluded/greeting.spec.ts",
        "import { expect, it } from 'vitest';
         import { greeting } from '../greeting';
         it('says hello', () => { expect(greeting('a')).toBe('hello a'); });",
    ),
    (
        "src/count.ts",
        "export function countTo(end: number) {
           let count = 0;
           while (count < end) { count++; }
           return count;
         }",
    ),
    (
        "src/count.spec.ts",
        "import { expect, it } from 'vitest';
         import { countTo } from './count';
         it('counts', () => { expect(countTo(3)).toBe(3); });",
    ),
    ("src/limits.ts", "export const limits = ['low', 'high'];"),
    (
        "src/limits.spec.ts",
        "import { expect, it } from 'vitest';
         import { limits } from './limits';
         it('starts', () => {});
         it('has two limits', () => { expect(limits).toHaveLength(2); });",
    ),
    (
        "src/pause.ts",
        "export function pause(milliseconds: number) {
           const cell = new Int32Array(new SharedArrayBuffer(4));
           return Atomics.wait(cell, 0, 0, milliseconds > 5 ? Infinity : 0);
         }",
    ),
    (
        "src/pause.spec.ts",
        "import { expect, it } from 'vitest';
         import { pause } from './pause';
         it('ends', () => { expect(pause(1)).toBe('timed-out'); });",
    ),
    (
        "src/stop.ts",
        "export const stopWhen = (broken: boolean) => {
           if (broken) process.kill(process.pid, 'SIGKILL');
         };",
    ),
    (
        "src/stop.spec.ts",
        "import { it } from 'vitest';
         import { stopWhen } from './stop';
         it('goes on', () => { stopWhen(false); });",
    ),
    (
        "src/mocked.spec.ts",
        "import { it, vi } from 'vitest';
         import { greeting } from './greeting';
         vi.mock('./greeting');
         it('is mocked', () => { greeting('a'); });",
    ),
    (
        "src/broken.spec.ts",
        "import { expect, it } from 'vitest';
         import { greeting } from './greeting';
         it('is wrong', () => { expect(greeting('a')).toBe('bye'); });",
    ),
    (
        "src/taken.ts",
        "const __tsmutant = 1;
         export const next = () => __tsmutant + 1;",
    ),
    (
        "src/taken.spec.ts",
        "import { expect, it } from 'vitest';
         import { next } from './taken';
         it('adds one', () => { expect(next()).toBe(2); });",
    ),
    ("src/legacy.cjs", "module.exports = { legacy: () => 1 };"),
    (
        "src/legacy.spec.ts",
        "import { expect, it } from 'vitest';
         import { legacy } from './legacy.cjs';
         it('is one', () => { expect(legacy()).toBe(1); });",
    ),
];

#[test]
fn each_kind_of_mutant_gets_its_status() {
    let Some(corpus) = corpus() else { return };
    let project = Project::with_dependencies_of(&corpus);
    for (name, text) in FILES {
        project.write(name, text);
    }
    let FinishedRun { report, output } = project.run(&["--jobs", "1", "--run-loop", "fast"]);

    let expect = |file: &str, mutator: &str, replacement: &str, status: &str, reason: &str| {
        let mutant = report.mutant(file, mutator, replacement);
        let found = mutant.status_reason.as_deref().unwrap_or_default();
        assert_eq!(mutant.status, status, "{file} {replacement}: {found}");
        assert!(found.contains(reason), "{file} {replacement}: {found}");
        mutant
    };
    let [equality, condition, text] =
        ["EqualityOperator", "ConditionalExpression", "StringLiteral"];

    let killed = expect(
        "src/age.ts",
        equality,
        "age < 18",
        "Killed",
        "expected false",
    );
    assert_eq!(report.killers(killed), ["src/age.spec.ts > accepts 30"]);
    let witness = |test_file: &str, selection: &str| {
        Some(Witness {
            test_file: test_file.into(),
            selection: selection.into(),
        })
    };
    assert_eq!(killed.witness, witness("src/age.spec.ts", "covering"));
    assert_eq!(
        report.covering_tests(killed),
        ["src/age.spec.ts > accepts 30"]
    );
    expect(
        "src/age.ts",
        equality,
        "age > 18",
        "Survived",
        "original value",
    );
    expect("src/age.ts", equality, "age <= 3", "NoCoverage", "");
    let excluded = expect(
        "src/greeting.ts",
        text,
        "\"\"",
        "Ignored",
        "src/broken.spec.ts",
    );
    let reason = excluded.status_reason.as_deref().unwrap();
    assert!(
        reason.contains("src/mocked.spec.ts is excluded: unsupported: vi.mock"),
        "{reason}"
    );

    let endless = "step budget";
    expect(
        "src/count.ts",
        "UpdateOperator",
        "count--",
        "Timeout",
        endless,
    );

    let loaded = "ArrayDeclaration";
    let loaded = expect("src/limits.ts", loaded, "[]", "Killed", "length");
    assert_eq!(loaded.witness, witness("src/limits.spec.ts", "whole"));
    assert_eq!(
        report.covering_tests(loaded),
        [
            "src/limits.spec.ts > has two limits",
            "src/limits.spec.ts > starts"
        ]
    );

    let blocked = "no answer in time";
    expect("src/pause.ts", condition, "true", "Timeout", blocked);
    let same = "original value";
    expect("src/pause.ts", condition, "false", "Survived", same);
    expect("src/stop.ts", condition, "true", "Killed", "two times");
    expect("src/stop.ts", text, "\"\"", "NoCoverage", "");

    for line in [
        "2 test files are excluded",
        "1 test files are kept with known failing tests",
        "src/broken.spec.ts: the test \"is wrong\" fails without a mutant",
        "src/mocked.spec.ts: unsupported: vi.mock",
        "src/legacy.spec.ts: unsupported: import of \"./legacy.cjs\": a CommonJS module of the project",
    ] {
        assert!(output.contains(line), "{output}");
    }
    let taken =
        "1 source files have no mutants, because they use the name __tsmutant\n  src/taken.ts\n";
    assert!(output.contains(taken), "{output}");
    assert!(!output.contains("src/excluded"), "{output}");
}

#[test]
fn a_mutant_that_an_excluded_test_file_can_reach_is_killed_or_not_checked() {
    let Some(corpus) = corpus() else { return };
    let project = Project::with_dependencies_of(&corpus);
    let source = "export const isAdult = (age: number) => age >= 18;
         export const title = () => 'person';
         export const unused = (age: number) => age < 3;";
    for (name, text) in [
        ("package.json", r#"{ "type": "module" }"#),
        ("src/alone.ts", source),
        ("src/shared.ts", source),
        (
            "src/good.spec.ts",
            "import { expect, it } from 'vitest';
             import * as alone from './alone';
             import * as shared from './shared';
             it.each([alone, shared])('has a person', ({ isAdult, title }) => {
               expect(isAdult(30)).toBe(true);
               expect(title()).toBeTypeOf('string');
             });",
        ),
        (
            "src/page.ts",
            "export const load = () => import('./shared');",
        ),
        (
            "src/page.spec.ts",
            "// @vitest-environment happy-dom
             import { expect, it } from 'vitest';
             import { load } from './page';
             it('has a title', async () => {
               expect((await load()).title()).toBe('person');
             });",
        ),
    ] {
        project.write(name, text);
    }
    let FinishedRun { report, output } = project.run(&["--jobs", "1", "--run-loop", "fast"]);

    let status = |file: &str, mutator: &str, replacement: &str| {
        let mutant = report.mutant(file, mutator, replacement);
        mutant.status.as_str()
    };
    for (mutator, replacement, alone, shared) in [
        ("EqualityOperator", "age < 18", "Killed", "Killed"),
        ("StringLiteral", "\"\"", "Survived", "Ignored"),
        ("EqualityOperator", "age > 18", "Survived", "Ignored"),
        ("EqualityOperator", "age <= 3", "NoCoverage", "Ignored"),
    ] {
        assert_eq!(status("src/alone.ts", mutator, replacement), alone);
        assert_eq!(status("src/shared.ts", mutator, replacement), shared);
    }

    let mutants = report.files.values().flat_map(|file| &file.mutants);
    let ignored: Vec<_> = mutants
        .filter(|mutant| mutant.status == "Ignored")
        .collect();
    for mutant in &ignored {
        assert_eq!(
            mutant.status_reason.as_deref(),
            Some(
                "not checked: the test file src/page.spec.ts is excluded: unsupported: test environment happy-dom"
            )
        );
    }
    let count = format!("{} mutants are not checked", ignored.len());
    assert!(output.contains(&count), "{output}");
    assert!(output.contains("src/page.spec.ts: unsupported"), "{output}");
}

#[test]
fn a_project_without_vitest_is_an_error() {
    let project = tempfile::TempDir::new().unwrap();
    std::fs::create_dir(project.path().join("src")).unwrap();
    std::fs::write(project.path().join("src/a.ts"), "export const a = 1;").unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_tsmutant"))
        .arg("run")
        .arg(project.path())
        .current_dir(project.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let errors = String::from_utf8(output.stderr).unwrap();
    assert!(errors.contains("vitest is not installed"), "{errors}");
}
