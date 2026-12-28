use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::project::{FinishedRun, Project, corpus};

const PACKAGE: (&str, &str) = ("package.json", r#"{ "type": "module" }"#);
const LOCKFILE: (&str, &str) = ("package-lock.json", r#"{ "lockfileVersion": 3 }"#);
const AGE: (&str, &str) = (
    "src/age.ts",
    "export const isAdult = (age: number) => age >= 18;",
);
const LIMIT: (&str, &str) = ("src/limit.ts", "export const limit = () => 10 + 5;");
const PROJECT: [(&str, &str); 7] = [
    PACKAGE,
    LOCKFILE,
    AGE,
    (
        "src/age.spec.ts",
        "import { expect, it } from 'vitest';
         import { isAdult } from './age';
         it('knows an adult', () => { expect(isAdult(18)).toBe(true); });
         it('does nothing', () => {});",
    ),
    LIMIT,
    (
        "src/price.ts",
        "import { limit } from './limit';
         export const isCheap = (price: number) => price < limit();",
    ),
    (
        "src/price.spec.ts",
        "import { expect, it } from 'vitest';
         import { isCheap } from './price';
         it('knows a cheap price', () => { expect(isCheap(3)).toBe(true); });
         it('does nothing', () => {});",
    ),
];
const BOTH: [&str; 2] = ["src/age.spec.ts", "src/price.spec.ts"];

struct CachedProject(Project);

struct Work {
    measured_files: usize,
    files_with_evidence_runs: BTreeSet<String>,
    worker_starts: u32,
}

impl CachedProject {
    fn new(files: &[(&str, &str)]) -> Option<Self> {
        let project = Project::with_dependencies_of(&corpus()?);
        for (name, text) in files {
            project.write(name, text);
        }
        Some(Self(project))
    }

    fn run(&self) -> (FinishedRun, Work) {
        self.run_with(&[], &[])
    }

    fn run_with(&self, options: &[&str], variables: &[(&str, &str)]) -> (FinishedRun, Work) {
        let trace = self.0.path("reports/trace.jsonl");
        fs::create_dir_all(trace.parent().unwrap()).unwrap();
        let mut all = vec!["--jobs", "2", "--trace", trace.to_str().unwrap()];
        all.extend(options);
        let finished = self.0.run_with_variables(&all, variables);
        let test_files = self.test_files();
        let files_with_evidence_runs = fs::read_to_string(trace)
            .unwrap()
            .lines()
            .map(|line| {
                let run: Value = serde_json::from_str(line).unwrap();
                let file = usize::try_from(run["file"].as_u64().unwrap()).unwrap();
                test_files[file].clone()
            })
            .collect();
        let work = Work {
            measured_files: number_before(&finished.output, " test files measured"),
            files_with_evidence_runs,
            worker_starts: number_before(&finished.output, " worker starts")
                .try_into()
                .unwrap(),
        };
        (finished, work)
    }

    fn test_files(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(self.0.path("src"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.ends_with(".spec.ts"))
            .map(|name| format!("src/{name}"))
            .collect();
        names.sort();
        names
    }

    fn assert_runs(&self, expected: &[&str], change: &str) {
        let (cached, work) = self.run();
        assert_eq!(
            work.files_with_evidence_runs,
            expected.iter().map(|&file| file.into()).collect(),
            "{change}"
        );
        assert_eq!(work.measured_files, expected.len(), "{change}");
        if expected.is_empty() {
            assert_eq!(work.worker_starts, 0, "{change}");
        }
        self.assert_equals_run_with_no_cache(&cached, change);
    }

    fn assert_equals_run_with_no_cache(&self, cached: &FinishedRun, change: &str) {
        let (fresh, _) = self.run_with(&["--no-cache"], &[]);
        assert_eq!(cached.report.files, fresh.report.files, "{change}");
    }

    fn records(&self) -> Vec<PathBuf> {
        let below = |directory: PathBuf| -> Vec<PathBuf> {
            fs::read_dir(directory)
                .map(|entries| entries.map(|entry| entry.unwrap().path()).collect())
                .unwrap_or_default()
        };
        below(self.0.path("node_modules/.cache/tsmutant"))
            .into_iter()
            .flat_map(below)
            .collect()
    }
}

fn number_before(output: &str, words: &str) -> usize {
    let before = &output[..output.find(words).unwrap_or_else(|| panic!("{output}"))];
    let number = before.rsplit(char::is_whitespace).next().unwrap();
    number.parse().unwrap()
}

#[test]
fn a_second_run_with_no_change_runs_nothing() {
    let Some(project) = CachedProject::new(&PROJECT) else {
        return;
    };
    project.assert_runs(&BOTH, "first run");
    project.assert_runs(&[], "second run");
}

#[test]
fn a_change_runs_only_the_test_files_that_it_can_affect() {
    let Some(project) = CachedProject::new(&PROJECT) else {
        return;
    };
    project.run();
    let looser_test = "import { expect, it } from 'vitest';
         import { isAdult } from './age';
         it('has an answer', () => { expect(isAdult(18)).toBeTypeOf('boolean'); });";
    let changes: [(&str, &str, &[&str]); 8] = [
        (
            AGE.0,
            "export const isAdult = (age: number) => age > 17;",
            &BOTH[..1],
        ),
        (AGE.0, AGE.1, &[]),
        (LIMIT.0, "export const limit = () => 2 * 5;", &BOTH[1..]),
        (LIMIT.0, LIMIT.1, &[]),
        ("src/age.spec.ts", looser_test, &BOTH[..1]),
        (
            PACKAGE.0,
            r#"{ "type": "module", "version": "2.0.0" }"#,
            &BOTH,
        ),
        (LOCKFILE.0, r#"{ "lockfileVersion": 2 }"#, &BOTH),
        (
            "vitest.config.ts",
            "export default { test: { testTimeout: 4000 } };",
            &BOTH,
        ),
    ];
    for (file, text, expected) in changes {
        project.0.write(file, text);
        project.assert_runs(expected, &format!("{file}: {text}"));
    }
    project.0.write("README.md", "a file that no test imports");
    project.assert_runs(&[], "a new file that is not a module");
}

#[test]
fn a_mutant_keeps_its_results_when_the_mutants_before_it_get_other_numbers() {
    let Some(project) = CachedProject::new(&PROJECT) else {
        return;
    };
    project.run();
    let longer = "export const isAdult = (age: number) => age >= 18 && age < 200;";
    project.0.write(AGE.0, longer);
    project.assert_runs(&BOTH[..1], "more mutants in the first module");
    project.0.write(AGE.0, &format!("\n\n{longer}"));
    project.assert_runs(&BOTH[..1], "the same mutants on other lines");
}

#[test]
fn a_new_test_file_does_not_run_the_other_files() {
    let Some(project) = CachedProject::new(&PROJECT) else {
        return;
    };
    project.run();
    project.0.write(
        "src/a.spec.ts",
        "import { expect, it } from 'vitest';
         import { isAdult } from './age';
         it('knows a child', () => { expect(isAdult(17)).toBe(false); });",
    );
    project.assert_runs(&["src/a.spec.ts"], "a new first test file");
}

#[test]
fn a_changed_snapshot_runs_its_test_file() {
    let snapshot =
        |value: &str| format!("// Vitest Snapshot v1\n\nexports[`has a limit 1`] = `{value}`;\n");
    let Some(project) = CachedProject::new(&[
        PACKAGE,
        LOCKFILE,
        LIMIT,
        (
            "src/limit.spec.ts",
            "import { expect, it } from 'vitest';
             import { limit } from './limit';
             it('has a limit', () => { expect(limit()).toMatchSnapshot(); });",
        ),
    ]) else {
        return;
    };
    let file = "src/__snapshots__/limit.spec.ts.snap";
    project.0.write(file, &snapshot("15"));
    project.assert_runs(&["src/limit.spec.ts"], "first run");
    project.assert_runs(&[], "second run");
    project.0.write(file, &snapshot("16"));
    let (changed, work) = project.run();
    assert_eq!(work.measured_files, 1);
    let known = &changed.report.config["knownFailingTests"];
    let message = &known["src/limit.spec.ts"]["has a limit"];
    assert!(message.is_string(), "{known}");
    project.assert_equals_run_with_no_cache(&changed, "a wrong snapshot");
}

#[test]
fn a_file_that_reads_the_environment_runs_again_when_a_variable_changes() {
    let Some(project) = CachedProject::new(&[
        PACKAGE,
        LOCKFILE,
        AGE,
        PROJECT[3],
        (
            "src/level.spec.ts",
            "import { expect, it } from 'vitest';
             import { isAdult } from './age';
             it('has a level', () => {
               expect(isAdult(Number(process.env['SHLVL']))).toBeTypeOf('boolean');
             });",
        ),
    ]) else {
        return;
    };
    let run = |level| project.run_with(&[], &[("SHLVL", level)]).1;
    assert_eq!(run("3").measured_files, 2);
    assert_eq!(run("3").measured_files, 0);
    let again = run("20");
    assert_eq!(again.measured_files, 1);
    let unaffected = "src/age.spec.ts";
    assert!(!again.files_with_evidence_runs.contains(unaffected));
    let with_zone = project.run_with(&[], &[("SHLVL", "20"), ("TZ", "Asia/Tokyo")]);
    assert_eq!(with_zone.1.measured_files, 2);
}

#[test]
fn results_that_can_change_with_no_change_of_the_key_run_again() {
    let test_with = |setup: &str, input: &str| {
        format!(
            "import {{ expect, it }} from 'vitest';
             import {{ isAdult }} from './age';
             {setup}
             it('has an answer', () => {{ expect(isAdult({input})).toBe(true); }});"
        )
    };
    let reads_a_file = test_with(
        "import { readFileSync } from 'node:fs';",
        "Number(readFileSync('age.txt', 'utf8'))",
    );
    let takes_random_paths = test_with(
        "for (let left = Math.random() * 1e6; left > 0; left--) isAdult(left);",
        "18",
    );
    let fails = test_with("", "1");
    let Some(project) = CachedProject::new(&[
        PACKAGE,
        LOCKFILE,
        AGE,
        ("age.txt", "18"),
        ("src/fails.spec.ts", &fails),
        ("src/random.spec.ts", &takes_random_paths),
        ("src/reads.spec.ts", &reads_a_file),
    ]) else {
        return;
    };
    project.run();
    let (second, work) = project.run();
    assert_eq!(work.measured_files, 2);
    assert!(
        !work.files_with_evidence_runs.contains("src/reads.spec.ts"),
        "{}",
        second.output
    );
    assert_eq!(project.records().len(), 1);
    project.0.write("age.txt", "19");
    let (third, work) = project.run();
    assert_eq!(work.measured_files, 3);
    project.assert_equals_run_with_no_cache(&third, "a changed file that a test reads");
}

fn project_without(name: &str) -> Vec<(&'static str, &'static str)> {
    PROJECT
        .into_iter()
        .filter(|(file, _)| *file != name)
        .collect()
}

fn age_spec(setup: &str, input: &str) -> String {
    format!(
        "import {{ expect, it }} from 'vitest';
         import {{ isAdult }} from './age';
         {setup}
         it('has an answer', async () => {{ expect(isAdult({input})).toBe(true); }});"
    )
}

#[test]
fn a_file_that_imports_node_modules_with_no_use_of_them_is_kept() {
    let spec = age_spec(
        "import { readFileSync } from 'node:fs';
         import { spawn } from 'node:child_process';
         const reach = () => [readFileSync('a'), spawn('a'), fetch('a')];",
        "typeof reach === 'function' ? 18 : 0",
    );
    let files = [PACKAGE, LOCKFILE, AGE, ("src/age.spec.ts", spec.as_str())];
    let Some(project) = CachedProject::new(&files) else {
        return;
    };
    project.assert_runs(&["src/age.spec.ts"], "first run");
    project.assert_runs(&[], "second run");
}

#[test]
fn a_file_that_a_test_reads_or_looks_for_is_an_input_of_that_test_only() {
    let spec = age_spec(
        "import { existsSync, readFileSync } from 'node:fs';",
        "existsSync('data/override') ? 40 : Number(readFileSync('data/age.txt', 'utf8'))",
    );
    let mut files = project_without("src/age.spec.ts");
    files.extend([("data/age.txt", "18"), ("src/reads.spec.ts", spec.as_str())]);
    let Some(project) = CachedProject::new(&files) else {
        return;
    };
    project.run();
    project.assert_runs(&[], "no change");
    project.0.write("data/other.txt", "not read");
    project.assert_runs(&[], "a file that no test reads");
    project.0.write("data/age.txt", "19");
    project.assert_runs(&["src/reads.spec.ts"], "a changed file");
    project.0.write("data/age.txt", "18");
    project.assert_runs(&[], "the first text again");
    project.0.write("data/override", "");
    project.assert_runs(&["src/reads.spec.ts"], "a file that was absent");
}

#[test]
fn a_file_that_reaches_outside_the_project_is_not_kept() {
    let outside = tempfile::NamedTempFile::new().unwrap();
    fs::write(outside.path(), "18").unwrap();
    let reads = age_spec(
        "import { readFileSync } from 'node:fs';",
        &format!("Number(readFileSync({:?}, 'utf8'))", outside.path()),
    );
    let fetches = age_spec(
        "const status = () => fetch('http://127.0.0.1:1').then(() => 0, () => 18);",
        "await status()",
    );
    let Some(project) = CachedProject::new(&[
        PACKAGE,
        LOCKFILE,
        AGE,
        ("src/fetches.spec.ts", &fetches),
        ("src/plain.spec.ts", &age_spec("", "18")),
        ("src/reads.spec.ts", &reads),
    ]) else {
        return;
    };
    for run in ["first", "second"] {
        let (finished, work) = project.run();
        assert_eq!(
            work.measured_files,
            if run == "first" { 3 } else { 2 },
            "{run}"
        );
        for effect in ["fetch", "fs read outside project"] {
            let refusal = format!(
                "1 test files are not in the cache: it performed external I/O during baseline/run: {effect}"
            );
            assert!(finished.output.contains(&refusal), "{}", finished.output);
        }
    }
    assert_eq!(project.records().len(), 1);
    fs::write(outside.path(), "17").unwrap();
    let (changed, _) = project.run();
    project.assert_equals_run_with_no_cache(&changed, "a changed file outside the project");
}

#[test]
fn a_file_that_imports_a_package_depends_only_on_what_the_package_reads() {
    let spec = age_spec(
        "import exists from 'path-exists';",
        "exists.sync('fixtures') ? 40 : 18",
    );
    let files = [PACKAGE, LOCKFILE, AGE, ("src/age.spec.ts", spec.as_str())];
    let Some(project) = CachedProject::new(&files) else {
        return;
    };
    let measured = |value| {
        let variables = [("OX_SAMPLE_UNUSED", value)];
        project.run_with(&[], &variables).1.measured_files
    };
    assert_eq!(measured("1"), 1);
    project.0.write("README.md", "a file that no test reads");
    assert_eq!(measured("2"), 0);
    fs::create_dir(project.0.path("fixtures")).unwrap();
    assert_eq!(measured("2"), 1);
}

#[test]
fn a_stock_file_runs_again_only_when_one_of_its_inputs_changes() {
    let reads = age_spec(
        "import { readFileSync } from 'node:fs';",
        "Number(readFileSync('src/limit.ts', 'utf8').length) + Number(process.env.OX_SAMPLE_AGE)",
    );
    let config = "import { minutes } from './src/minutes';
         export default { test: { testTimeout: Number(process.env.OX_SAMPLE_LIMIT) * minutes() } };";
    let minutes = "import { expect, it } from 'vitest';
         import { minutes } from './minutes';
         it('is a time', () => { expect(minutes()).toBeGreaterThan(0); });";
    let mut files = project_without("src/age.spec.ts");
    files.extend([
        ("src/reads.spec.ts", reads.as_str()),
        ("vitest.config.ts", config),
        ("src/minutes.ts", "export const minutes = () => 2 - 1;"),
        ("src/minutes.spec.ts", minutes),
        ("reports/.keep", ""),
    ]);
    let Some(project) = CachedProject::new(&files) else {
        return;
    };
    let run = |age: &str, limit: &str, unused: &str| {
        let variables = [
            ("OX_SAMPLE_AGE", age),
            ("OX_SAMPLE_LIMIT", limit),
            ("OX_SAMPLE_UNUSED", unused),
        ];
        let options = ["--run-loop", "stock"];
        let (finished, work) = project.run_with(&options, &variables);
        let (fresh, _) = project.run_with(&[&options[..], &["--no-cache"]].concat(), &variables);
        assert_eq!(finished.report.files, fresh.report.files);
        (work.measured_files, work.files_with_evidence_runs)
    };
    let of = |files: &[&str]| -> (usize, BTreeSet<String>) {
        (files.len(), files.iter().map(|&file| file.into()).collect())
    };
    let [minutes, price, reads] = [
        "src/minutes.spec.ts",
        "src/price.spec.ts",
        "src/reads.spec.ts",
    ];
    let all = [minutes, price, reads];
    assert_eq!(run("18", "4000", "1"), of(&all));
    assert_eq!(run("18", "4000", "2"), of(&[]));
    assert_eq!(run("19", "4000", "2"), of(&[reads]));
    assert_eq!(run("19", "4500", "2"), of(&all));
    project
        .0
        .write(AGE.0, "export const isAdult = (age: number) => age > 17;");
    assert_eq!(run("19", "4500", "2"), of(&[reads]));
    project
        .0
        .write(LIMIT.0, "export const limit = () => 2 * 5;");
    assert_eq!(run("19", "4500", "2"), of(&[price, reads]));
    project.0.write("vitest.config.ts", &format!("{config}\n"));
    assert_eq!(run("19", "4500", "2"), of(&all));
    project
        .0
        .write("src/minutes.ts", "export const minutes = () => 3 - 1;");
    assert_eq!(run("19", "4500", "2"), of(&all));
}

#[test]
fn a_module_that_a_vite_plugin_reads_is_an_input_of_each_stock_file() {
    let spec = age_spec("", "TEXT_LENGTH");
    let mut files = project_without("src/age.spec.ts");
    files.extend([
        ("src/age.spec.ts", spec.as_str()),
        (
            "vitest.config.ts",
            "import { readFileSync } from 'node:fs';
             const length = () => String(readFileSync('src/limit.ts', 'utf8').length);
             const transform = (code: string) => code.replace('TEXT_LENGTH', length);
             export default { plugins: [{ name: 'length', enforce: 'pre', transform }] };",
        ),
        ("reports/.keep", ""),
    ]);
    let Some(project) = CachedProject::new(&files) else {
        return;
    };
    let measured = || {
        project
            .run_with(&["--run-loop", "stock"], &[])
            .1
            .measured_files
    };
    assert_eq!(measured(), 2);
    assert_eq!(measured(), 0);
    project.0.write(LIMIT.0, "export const limit = () => 15;");
    assert_eq!(measured(), 2);
}

#[test]
fn a_failure_that_can_depend_on_processor_time_is_not_kept() {
    let spec = "import { expect, it } from 'vitest';
         import { isAdult } from './age';
         it('knows an adult', () => {
           Date.now();
           expect(isAdult(18)).toBe(true);
           expect(isAdult(17)).toBe(false);
         });";
    let files = [PACKAGE, LOCKFILE, AGE, ("src/age.spec.ts", spec)];
    let Some(project) = CachedProject::new(&files) else {
        return;
    };
    project.run();
    let (cached, work) = project.run();
    assert_eq!(work.measured_files, 0);
    assert_eq!(
        work.files_with_evidence_runs,
        BTreeSet::from(["src/age.spec.ts".into()])
    );
    project.assert_equals_run_with_no_cache(&cached, "no change");
}

#[test]
fn a_project_with_no_lockfile_keeps_no_results() {
    let Some(project) = CachedProject::new(&project_without(LOCKFILE.0)) else {
        return;
    };
    project.run();
    let (second, work) = project.run();
    assert_eq!(work.measured_files, 2);
    assert!(second.output.contains("no lockfile"), "{}", second.output);
}

#[test]
fn a_record_that_is_damaged_or_has_another_format_is_ignored() {
    let Some(project) = CachedProject::new(&PROJECT) else {
        return;
    };
    let damages: [fn(Vec<u8>) -> Vec<u8>; 4] = [
        |record| record[..record.len() / 2].into(),
        |_| vec![],
        |record| {
            String::from_utf8(record)
                .unwrap()
                .replacen("results 2", "results 0", 1)
                .into()
        },
        |record| {
            String::from_utf8(record)
                .unwrap()
                .replace("failed", "passed")
                .into()
        },
    ];
    for (number, damage) in damages.into_iter().enumerate() {
        project.run();
        let records = project.records();
        assert_eq!(records.len(), 2);
        for record in records {
            let whole = fs::read(&record).unwrap();
            fs::write(record, damage(whole)).unwrap();
        }
        project.assert_runs(&BOTH, &format!("damage {number}"));
    }
}

#[test]
fn the_cache_option_moves_the_records_and_no_cache_writes_none() {
    let Some(project) = CachedProject::new(&PROJECT) else {
        return;
    };
    project.run_with(&["--no-cache"], &[]);
    let other = project.0.path("other");
    let other_text = other.to_str().unwrap();
    project.run_with(&["--cache", other_text], &[]);
    assert!(!project.0.path("node_modules/.cache").exists());
    let (_, work) = project.run_with(&["--cache", other_text], &[]);
    assert_eq!(work.worker_starts, 0);
}

#[test]
fn two_runs_at_the_same_time_leave_a_correct_cache() {
    let Some(project) = CachedProject::new(&PROJECT) else {
        return;
    };
    let mut runs: Vec<_> = (0..2)
        .map(|_| project.0.command(&["--jobs", "1"]).spawn().unwrap())
        .collect();
    for run in &mut runs {
        assert!(run.wait().unwrap().success());
    }
    project.assert_runs(&[], "after two runs at the same time");
}

#[test]
fn random_edits_give_the_statuses_of_a_run_with_no_cache() {
    let Some(project) = CachedProject::new(&PROJECT) else {
        return;
    };
    let mut random = fastrand::Rng::with_seed(7);
    for step in 0..10 {
        let number = random.u32(0..4);
        let operator = ["<", "<=", ">", ">="][random.usize(0..4)];
        let (file, text) = match random.u32(0..4) {
            0 => (
                "src/age.ts",
                format!(
                    "import {{ limit }} from './limit';
                     export const isAdult = (age: number) => age + limit() {operator} {number};"
                ),
            ),
            1 => ("src/limit.ts", format!("export const limit = () => {number} + 5;")),
            2 => (
                "src/price.ts",
                format!(
                    "import {{ isAdult }} from './age';
                     export const isCheap = (price: number) => isAdult(price) || price {operator} 4;"
                ),
            ),
            _ => (
                "src/age.spec.ts",
                format!(
                    "import {{ expect, it }} from 'vitest';
                     import {{ isAdult }} from './age';
                     it('has an answer', () => {{ expect(isAdult({number})).toBeTypeOf('boolean'); }});"
                ),
            ),
        };
        project.0.write(file, &text);
        let (cached, _) = project.run();
        project.assert_equals_run_with_no_cache(&cached, &format!("step {step}: {file} {text}"));
    }
}

#[test]
fn a_mutant_that_stops_the_worker_runs_again() {
    let Some(project) = CachedProject::new(&[
        PACKAGE,
        LOCKFILE,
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
    ]) else {
        return;
    };
    project.run();
    let (second, work) = project.run();
    assert_eq!(work.measured_files, 0);
    assert_eq!(
        work.files_with_evidence_runs,
        BTreeSet::from(["src/stop.spec.ts".into()])
    );
    project.assert_equals_run_with_no_cache(&second, "a mutant that stops the worker");
}

#[test]
fn a_run_with_fewer_mutated_modules_does_not_give_its_results_to_a_full_run() {
    let Some(project) = CachedProject::new(&PROJECT) else {
        return;
    };
    project.run_with(&["--mutate", "src/price.ts"], &[]);
    project.assert_runs(&BOTH, "a full run");
}

#[test]
fn a_run_that_stops_in_the_middle_leaves_a_correct_cache() {
    let Some(project) = CachedProject::new(&PROJECT) else {
        return;
    };
    for milliseconds in [300, 600, 700, 800, 900, 1000] {
        let mut run = project.0.command(&["--jobs", "2"]).spawn().unwrap();
        thread::sleep(Duration::from_millis(milliseconds));
        let _ = run.kill();
        run.wait().unwrap();
    }
    let (after, _) = project.run();
    project.assert_equals_run_with_no_cache(&after, "after stopped runs");
}
