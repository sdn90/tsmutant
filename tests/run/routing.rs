use std::collections::BTreeMap;
use std::fs;

use serde_json::{Value, json};

use crate::project::FinishedRun;
use crate::stock::{FAST, LOCKFILE, PACKAGE, PLAIN, STOCK, project_of, statuses, without_cache};

const AUTO: [&str; 4] = ["--jobs", "2", "--run-loop", "auto"];

const AGE: (&str, &str) = (
    "src/age.ts",
    "export const isAdult = (age: number) => age >= 18;
     export const label = () => 'person';
     export const unused = (age: number) => age < 3;",
);
const PLAIN_SPEC: (&str, &str) = (
    "src/age.spec.ts",
    "import { expect, it } from 'vitest';
     import { isAdult, label } from './age';
     it('accepts 30', () => { expect(isAdult(30)).toBe(true); });
     it('has a label', () => { expect(label()).toBeTypeOf('string'); });",
);
const MOCKING_SPEC: (&str, &str) = (
    "src/mocking.spec.ts",
    "import { expect, it, vi } from 'vitest';
     import { label } from './age';
     import { other } from './other';
     vi.mock('./other', () => ({ other: () => 'mock' }));
     it('has the exact label', () => { expect(label() + other()).toBe('personmock'); });",
);
const OTHER: (&str, &str) = ("src/other.ts", "export const other = () => 'other';");
const PAGE_SPEC: (&str, &str) = (
    "src/page.spec.ts",
    "// @vitest-environment happy-dom
     import { expect, it } from 'vitest';
     import { isAdult } from './age';
     it('refuses 17', () => {
       document.title = String(isAdult(17));
       expect(document.title).toBe('false');
     });",
);
const ACTUAL_SPEC: (&str, &str) = (
    "src/actual.spec.ts",
    "import { expect, it, vi } from 'vitest';
     it('has other text', async () => {
       const { other } = await vi.importActual<typeof import('./other')>('./other');
       expect(other()).toBe('other');
     });",
);
const MIXED: [(&str, &str); 8] = [
    PACKAGE,
    LOCKFILE,
    AGE,
    OTHER,
    PLAIN_SPEC,
    MOCKING_SPEC,
    PAGE_SPEC,
    ACTUAL_SPEC,
];

fn measured_files(output: &str) -> &str {
    let line = output
        .lines()
        .find(|line| line.ends_with(" test files measured"));
    line.unwrap().split(' ').next().unwrap()
}

#[test]
fn a_project_that_the_fast_loop_supports_runs_as_with_fast_and_never_opens_stock_vitest() {
    let mut files = PLAIN[..10].to_vec();
    files.push((
        "vitest.config.ts",
        "import { appendFileSync } from 'node:fs';
         appendFileSync(process.env['CONFIG_LOADS'], 'x');
         export default { test: { testTimeout: 1000 } };",
    ));
    let Some(project) = project_of(&files) else {
        return;
    };
    let config_loads = tempfile::TempDir::new().unwrap();
    let run = |name: &str, options: &[&str]| {
        let log = config_loads.path().join(name);
        let variables = [("CONFIG_LOADS", log.to_str().unwrap())];
        let finished = project.run_with_variables(&without_cache(options), &variables);
        (finished, fs::read_to_string(&log).unwrap().len())
    };
    let (fast, loads_with_fast) = run("fast", &FAST);
    let (auto, loads_with_auto) = run("auto", &AUTO);
    let (_, loads_with_stock) = run("stock", &STOCK);
    assert_eq!(statuses(&auto.report), statuses(&fast.report));
    assert_eq!(loads_with_auto, loads_with_fast);
    assert!(loads_with_stock > loads_with_fast);
    let loops = auto.report.config["testFileLoops"].as_object().unwrap();
    assert_eq!(loops.len(), 4);
    assert!(loops.values().all(|of_file| of_file["runLoop"] == "fast"));
}

#[test]
fn each_file_runs_in_its_own_loop_and_the_verdicts_equal_those_of_stock_vitest() {
    let Some(project) = project_of(&MIXED) else {
        return;
    };
    let fast = project.run(&without_cache(&FAST));
    let stock = project.run(&without_cache(&STOCK));
    let FinishedRun { report, output } = project.run(&without_cache(&AUTO));

    assert_eq!(statuses(&report), statuses(&stock.report));
    let in_stock = |reason: &str| json!({ "runLoop": "stock", "refusedByFastLoop": reason });
    assert_eq!(
        report.config["testFileLoops"],
        json!({
            "src/age.spec.ts": { "runLoop": "fast" },
            "src/mocking.spec.ts": in_stock("vi.mock"),
            "src/page.spec.ts": in_stock("test environment happy-dom"),
            "src/actual.spec.ts": in_stock("vi.importActual"),
        })
    );
    assert!(
        output.contains("3 test files ran in stock vitest"),
        "{output}"
    );
    assert!(output.contains("src/mocking.spec.ts: vi.mock"), "{output}");

    let exact_label = |report: &crate::report::Report| {
        let mutant = report.mutant("src/age.ts", "StringLiteral", "\"\"");
        (mutant.status.clone(), report.killers(mutant))
    };
    assert_eq!(exact_label(&fast.report).0, "Ignored");
    assert_eq!(
        exact_label(&report),
        (
            "Killed".into(),
            vec!["src/mocking.spec.ts > has the exact label".into()]
        )
    );
}

#[test]
fn a_file_that_fails_only_in_the_fast_loop_runs_in_stock_vitest() {
    let Some(project) = project_of(&[
        PACKAGE,
        OTHER,
        (
            "src/other.spec.ts",
            "import { expect, it } from 'vitest';
             import { other } from './other';
             it('reads function text', () => {
               const branch = (positive: boolean) => {
                 if (positive) {
                   return 1;
                 }
                 return -1;
               };
               expect(branch.toString()).toContain('};');
             });
             it('has a text', () => { expect(other()).toBe('other'); });",
        ),
    ]) else {
        return;
    };
    let status = |options: &[&str]| {
        let FinishedRun { report, output } = project.run(&without_cache(options));
        let status = &report
            .mutant("src/other.ts", "StringLiteral", "\"\"")
            .status;
        (
            status.clone(),
            report.config["testFileLoops"].clone(),
            output,
        )
    };
    let (_, _, output) = status(&FAST);
    assert!(output.contains("known failing tests"), "{output}");
    let (verdict, loops, output) = status(&AUTO);
    assert_eq!(verdict, "Killed", "{output}");
    assert_eq!(loops["src/other.spec.ts"]["runLoop"], "stock");
    let reason = loops["src/other.spec.ts"]["refusedByFastLoop"].as_str();
    assert!(reason.unwrap().contains("reads function text"));
}

#[test]
fn a_file_that_fails_in_both_loops_is_excluded_with_its_reason_and_has_no_loop() {
    let Some(project) = project_of(&[
        PACKAGE,
        OTHER,
        (
            "src/other.spec.ts",
            "import { beforeAll, it } from 'vitest';
             import { other } from './other';
             beforeAll(() => { throw new Error('red'); });
             it('has a text', () => { other(); });",
        ),
    ]) else {
        return;
    };
    let FinishedRun { report, .. } = project.run(&without_cache(&AUTO));
    assert_eq!(report.config["testFileLoops"], json!({}));
    let reason = report.config["excludedTestFiles"]["src/other.spec.ts"].as_str();
    assert!(reason.unwrap().contains("Error: red"), "{reason:?}");
}

#[test]
fn a_plugin_of_the_project_sends_each_file_to_stock_vitest() {
    let Some(project) = project_of(&[
        PACKAGE,
        OTHER,
        (
            "src/other.spec.ts",
            "import { expect, it } from 'vitest';
             import { other } from './other';
             const expected = 'any';
             it('has a text', () => {
               if (expected === 'exact') expect(other()).toBe('other');
             });",
        ),
        (
            "vitest.config.ts",
            "export default { plugins: [{
               name: 'exact',
               enforce: 'pre',
               transform: (code: string, id: string) =>
                 id.endsWith('.spec.ts') ? code.replace(/(['\"])any\\1/, '\"exact\"') : undefined,
             }] };",
        ),
    ]) else {
        return;
    };
    let run = |options: &[&str]| {
        let report = project.run(&without_cache(options)).report;
        let loops = report.config["testFileLoops"]["src/other.spec.ts"].clone();
        let mutant = report.mutant("src/other.ts", "StringLiteral", "\"\"");
        (mutant.status.clone(), loops)
    };
    assert_eq!(
        run(&STOCK),
        ("Killed".into(), json!({ "runLoop": "stock" }))
    );
    let reason = "project setting: plugin exact";
    let refused = json!({ "runLoop": "stock", "refusedByFastLoop": reason });
    assert_eq!(run(&AUTO), ("Killed".into(), refused));
}

#[test]
fn a_kept_result_counts_only_for_the_loop_that_made_it() {
    let Some(project) = project_of(&MIXED[..7]) else {
        return;
    };
    fs::create_dir(project.path("reports")).unwrap();
    let run = |options: &[&str]| {
        let FinishedRun { report, output } = project.run(options);
        let loops: BTreeMap<String, Value> =
            serde_json::from_value(report.config["testFileLoops"].clone()).unwrap();
        (
            measured_files(&output).to_owned(),
            statuses_of(&report),
            loops,
        )
    };
    let first = run(&AUTO);
    assert_eq!(first.0, "3");
    let repeated = run(&AUTO);
    assert_eq!(repeated, ("0".into(), first.1.clone(), first.2));

    let (_, in_fast, loops) = run(&FAST);
    assert_eq!(loops.len(), 1);
    assert!(in_fast.values().any(|status| status == "Ignored"));

    let (measured, in_stock, _) = run(&STOCK);
    assert_eq!(measured, "1");
    assert_eq!(in_stock, first.1);
}

#[test]
fn a_run_of_stock_vitest_is_not_kept_as_a_run_of_the_fast_loop() {
    let Some(project) = project_of(&[PACKAGE, LOCKFILE, OTHER, ACTUAL_SPEC]) else {
        return;
    };
    let runs = [project.run(&AUTO), project.run(&AUTO)];
    for FinishedRun { report, output } in &runs {
        assert_eq!(measured_files(output), "1");
        assert!(output.contains("0 evidence runs\n"), "{output}");
        let mutant = report.mutant("src/other.ts", "StringLiteral", "\"\"");
        assert_eq!(mutant.status, "Killed");
    }
}

fn statuses_of(report: &crate::report::Report) -> BTreeMap<String, String> {
    let statuses = statuses(report).into_iter();
    statuses
        .map(|(mutant, status)| (mutant, status.to_owned()))
        .collect()
}
