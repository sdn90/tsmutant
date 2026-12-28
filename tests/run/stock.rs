use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::project::{FinishedRun, Project, corpus};
use crate::report::Report;

pub const STOCK: [&str; 4] = ["--jobs", "2", "--run-loop", "stock"];
pub const FAST: [&str; 4] = ["--jobs", "2", "--run-loop", "fast"];
const VITE_TEMPORARY_FILES: &str = "node_modules/.vite-temp";

pub const PACKAGE: (&str, &str) = ("package.json", r#"{ "type": "module" }"#);
pub const LOCKFILE: (&str, &str) = ("package-lock.json", r#"{ "lockfileVersion": 3 }"#);
const GREETING: (&str, &str) = (
    "src/greeting.ts",
    "export const greeting = (name: string) => 'hello ' + name;",
);

pub const PLAIN: [(&str, &str); 11] = [
    PACKAGE,
    LOCKFILE,
    (
        "src/age.ts",
        "export const isAdult = (age: number) => age >= 18;
         export const unused = (age: number) => age < 3;",
    ),
    (
        "src/age.spec.ts",
        "import { beforeAll, describe, expect, it } from 'vitest';
         import { isAdult } from './age';
         describe('an adult', () => {
           beforeAll(() => { if (!isAdult(18)) throw new Error('no adult'); });
           it('is 30', () => { expect(isAdult(30)).toBe(true); });
         });
         it('has a name', () => { expect(isAdult.name).toBe('isAdult'); });",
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
         it('counts', () => { expect(countTo(3)).toBe(3); });
         it('catches each error', () => { try { countTo(2); } catch {} });",
    ),
    ("src/limits.ts", "export const limits = ['low', 'high'];"),
    (
        "src/limits.spec.ts",
        "import { expect, it } from 'vitest';
         import { limits } from './limits';
         it.each(limits)('knows %s', (limit) => { expect(limit).toBeTypeOf('string'); });",
    ),
    (
        "src/delay.ts",
        "export const delay = (value: number) =>
           new Promise<number>((resolve) => setTimeout(() => resolve(value + 1), 5));",
    ),
    (
        "src/delay.spec.ts",
        "import { expect, it } from 'vitest';
         import { delay } from './delay';
         it.concurrent('waits', async () => { expect(await delay(1)).toBe(2); });
         it.concurrent('waits again', async () => { expect(await delay(-1)).toBe(0); });",
    ),
    (
        "vitest.config.ts",
        "export default { test: { testTimeout: 1000 } };",
    ),
];

pub fn project_of(files: &[(&str, &str)]) -> Option<Project> {
    let project = Project::with_dependencies_of(&corpus()?);
    for (name, text) in files {
        project.write(name, text);
    }
    Some(project)
}

pub fn without_cache<'o>(options: &[&'o str]) -> Vec<&'o str> {
    [options, &["--no-cache"]].concat()
}

pub fn statuses(report: &Report) -> BTreeMap<String, &str> {
    let mut statuses = BTreeMap::new();
    for (path, file) in &report.files {
        for mutant in &file.mutants {
            let name = format!("{path} {:?} {}", mutant.location, mutant.replacement);
            let status = match mutant.status.as_str() {
                "Killed" | "Timeout" => "Detected",
                other => other,
            };
            statuses.insert(name, status);
        }
    }
    statuses
}

fn files_below(directory: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let kind = fs::symlink_metadata(&path).unwrap();
        if kind.is_dir() {
            files.insert(path.clone(), vec![]);
            files.extend(files_below(&path));
        } else if kind.is_file() {
            let text = fs::read(&path).unwrap();
            files.insert(path, text);
        }
    }
    files
}

#[test]
fn both_run_loops_give_the_same_verdicts() {
    let Some(project) = project_of(&PLAIN) else {
        return;
    };
    let fast = project.run(&without_cache(&FAST));
    let stock = project.run(&without_cache(&STOCK));
    let expected = statuses(&fast.report);
    for status in ["Detected", "Survived", "NoCoverage"] {
        assert!(expected.values().any(|found| *found == status), "{status}");
    }
    assert_eq!(statuses(&stock.report), expected);
}

#[test]
fn stock_vitest_runs_the_files_that_the_fast_loop_excludes() {
    let Some(project) = project_of(&[
        PACKAGE,
        GREETING,
        (
            "src/welcome.ts",
            "import { greeting } from '@/greeting';
             export const welcome = () => greeting('you') + '!';",
        ),
        (
            "src/welcome.spec.ts",
            "import { expect, it, vi } from 'vitest';
             import { welcome } from '@/welcome';
             vi.mock('@/greeting', () => ({ greeting: () => 'hi' }));
             it('welcomes', () => { expect(welcome()).toBe('hi!'); });",
        ),
        (
            "src/setup.ts",
            "import { greeting } from '@/greeting';
             Object.assign(globalThis, { greeted: greeting('all') });",
        ),
        (
            "vitest.config.ts",
            "export default {
               resolve: { alias: { '@': new URL('./src', import.meta.url).pathname } },
               test: { setupFiles: ['./src/setup.ts'], globals: true },
             };",
        ),
    ]) else {
        return;
    };
    let options = |run_loop| {
        [
            without_cache(run_loop),
            vec!["--mutate", "src/{greeting,welcome}.ts"],
        ]
    };
    let fast = project.run(&options(&FAST).concat());
    assert!(
        statuses(&fast.report)
            .values()
            .all(|status| *status == "Ignored" || *status == "NoCoverage")
    );
    let FinishedRun { report, output } = project.run(&options(&STOCK).concat());
    assert!(!output.contains("excluded"), "{output}");
    let status =
        |file, mutator, replacement| report.mutant(file, mutator, replacement).status.as_str();
    assert_eq!(
        status("src/welcome.ts", "ArrowFunction", "undefined"),
        "Killed"
    );
    assert_eq!(
        status("src/greeting.ts", "ArrowFunction", "undefined"),
        "Survived"
    );
}

#[test]
fn a_result_of_one_run_loop_is_not_a_result_of_the_other() {
    let mut files = PLAIN[..8].to_vec();
    files.extend([
        (
            "src/node_modules/tool/index.js",
            "module.exports = { low: 'low' };",
        ),
        (
            "src/tool.spec.ts",
            "import { expect, it } from 'vitest';
             import tool from 'tool';
             import { limits } from './limits';
             it('agrees with the tool', () => { expect(limits[0]).toBe(tool.low); });",
        ),
    ]);
    let Some(project) = project_of(&files) else {
        return;
    };
    fs::create_dir(project.path("reports")).unwrap();
    let measured = |options: &[&str]| {
        let FinishedRun { report, output } = project.run(options);
        let line = output
            .lines()
            .find(|line| line.ends_with(" test files measured"));
        let count = line.unwrap().split(' ').next().unwrap().to_owned();
        (count, report.files)
    };
    let (fast_count, _) = measured(&FAST);
    let (stock_count, stock) = measured(&STOCK);
    assert_eq!((fast_count.as_str(), stock_count.as_str()), ("4", "4"));
    let (repeated_count, repeated) = measured(&STOCK);
    assert_eq!(repeated_count, "0");
    assert_eq!(repeated, stock);
    assert_eq!(measured(&FAST).0, "0");
}

#[test]
fn a_setup_file_that_reads_outside_the_project_keeps_no_stock_results() {
    let mut files = PLAIN[..4].to_vec();
    files.extend([
        (
            "src/setup.ts",
            "import { readdirSync } from 'node:fs'; readdirSync('/');",
        ),
        (
            "vitest.config.ts",
            "export default { test: { setupFiles: ['./src/setup.ts'] } };",
        ),
    ]);
    let Some(project) = project_of(&files) else {
        return;
    };
    project.run(&STOCK);
    let output = project.run(&STOCK).output;
    assert!(output.contains("1 test files measured"), "{output}");
    assert!(output.contains("fs read outside project"), "{output}");
}

#[test]
fn a_run_in_a_vm_context_has_verdicts_and_keeps_no_results() {
    let mut files = PLAIN[..4].to_vec();
    files.push((
        "vitest.config.ts",
        "export default { test: { pool: 'vmThreads' } };",
    ));
    let Some(project) = project_of(&files) else {
        return;
    };
    let first = project.run(&STOCK);
    let second = project.run(&STOCK);
    assert!(first.output.contains("Killed"), "{}", first.output);
    assert_eq!(first.report.files, second.report.files);
    assert!(
        second.output.contains("1 test files measured"),
        "{}",
        second.output
    );
    assert!(second.output.contains("a vm context"), "{}", second.output);
}

#[test]
fn a_module_that_only_vitest_loads_counts_as_an_import_of_the_test_file() {
    let Some(project) = project_of(&[
        PACKAGE,
        LOCKFILE,
        ("src/rate.ts", "export const rate = () => 3;"),
        (
            "src/rate.spec.ts",
            "import { expect, it, vi } from 'vitest';
             it('is wrong', async () => {
               const { rate } = await vi.importActual('./rate');
               expect(typeof rate).toBe('number'); });",
        ),
    ]) else {
        return;
    };
    project.run(&STOCK);
    let FinishedRun { report, output } = project.run(&STOCK);
    let mutant = report.mutant("src/rate.ts", "ArrowFunction", "undefined");
    assert_eq!(mutant.status, "Ignored");
    assert!(output.contains("1 test files measured"), "{output}");
    assert!(
        output.contains("loads a module that the static imports do not name"),
        "{output}"
    );
}

#[test]
fn an_import_that_differs_only_in_case_reaches_the_mutants_of_its_module() {
    let Some(project) = project_of(&[
        PACKAGE,
        GREETING,
        (
            "src/greeting.spec.ts",
            "import { expect, it } from 'vitest';
             import { greeting } from './GREETING';
             it('greets', () => { expect(greeting('a')).toBe('hello a'); });",
        ),
    ]) else {
        return;
    };
    if !project.path("src/GREETING.ts").exists() {
        return;
    }
    let report = project.run(&without_cache(&STOCK)).report;
    let mutant = report.mutant("src/greeting.ts", "StringLiteral", "\"\"");
    assert_eq!(mutant.status, "Killed");
}

#[test]
fn a_stock_run_writes_nothing_in_the_project() {
    let Some(project) = project_of(&PLAIN) else {
        return;
    };
    fs::create_dir(project.path(VITE_TEMPORARY_FILES)).unwrap();
    fs::create_dir(project.path("reports")).unwrap();
    let before = files_below(&project.path(""));
    project.run(&without_cache(&STOCK));
    fs::remove_file(project.path("reports/mutation.json")).unwrap();
    assert_eq!(files_below(&project.path("")), before);
}

#[test]
fn the_test_processes_end_when_tsmutant_ends() {
    let notes = tempfile::TempDir::new().unwrap();
    let left_by_the_run = tempfile::TempDir::new().unwrap();
    let Some(project) = project_of(&[
        PACKAGE,
        (
            "src/pause.ts",
            "export function pause(milliseconds: number) {
               const cell = new Int32Array(new SharedArrayBuffer(4));
               return Atomics.wait(cell, 0, 0, milliseconds > 5 ? Infinity : 0);
             }",
        ),
        (
            "src/pause.spec.ts",
            "import { writeFileSync } from 'node:fs';
             import { expect, it } from 'vitest';
             import { pause } from './pause';
             it('ends', () => {
               const note = process.env['NOTES'] + '/' + process.pid;
               writeFileSync(note, 'blocked');
               expect(pause(1)).toBe('timed-out');
               writeFileSync(note, 'ended');
             });",
        ),
    ]) else {
        return;
    };
    let mut run = project
        .command(&without_cache(&STOCK))
        .env("NOTES", notes.path())
        .env("TMPDIR", left_by_the_run.path())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let blocked_process = || {
        let notes = fs::read_dir(notes.path())
            .unwrap()
            .map(|note| note.unwrap().path());
        let is_blocked = |note: &PathBuf| fs::read(note).unwrap() == b"blocked";
        notes.into_iter().find(is_blocked)
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    let blocked = loop {
        assert!(Instant::now() < deadline, "no mutant blocks its test");
        let Some(note) = blocked_process() else {
            sleep(Duration::from_millis(20));
            continue;
        };
        sleep(Duration::from_millis(300));
        if blocked_process().as_ref() == Some(&note) {
            break note;
        }
    };
    run.kill().unwrap();
    run.wait().unwrap();
    let number = blocked
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let process = rustix::process::Pid::from_raw(number).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while rustix::process::test_kill_process(process).is_ok() {
        assert!(Instant::now() < deadline, "the process {number} still runs");
        sleep(Duration::from_millis(20));
    }
}

#[test]
fn multi_project_runs_each_spec_independently_with_visit_and_cache() {
    let Some(project) = project_of(&[
        PACKAGE,
        LOCKFILE,
        (
            "src/weight.ts",
            "declare const __UNIT__: string;
             export const weight = (count: number) => (__UNIT__ === 'kg' ? count * 2 : count);",
        ),
        (
            "src/large.ts",
            "export const isLarge = (flag: boolean) => flag;",
        ),
        (
            "src/setup.ts",
            "import { isLarge } from './large';
             if (!isLarge(true)) throw new Error('not large');",
        ),
        (
            "src/weight.spec.ts",
            "import { expect, it } from 'vitest';
             import { weight } from './weight';
             declare const __UNIT__: string;
             it('weighs', () => { expect(weight(3)).toBe(__UNIT__ === 'kg' ? 6 : 3); });",
        ),
        (
            "vitest.config.ts",
            "const inProject = (name: string, unit: string, setupFiles: string[]) => ({
               define: { __UNIT__: JSON.stringify(unit) },
               test: { name, setupFiles, include: ['src/*.spec.ts'] },
             });
             export default { test: { projects: [
               inProject('small', 'g', []),
               inProject('large', 'kg', ['./src/setup.ts']),
             ] } };",
        ),
    ]) else {
        return;
    };
    fs::create_dir(project.path("reports")).unwrap();
    let options = [STOCK.as_slice(), &["--mutate", "src/{weight,large}.ts"]].concat();
    let first = project.run(&options);
    assert_eq!(
        first
            .report
            .mutant("src/weight.ts", "ArithmeticOperator", "count / 2")
            .status,
        "Killed"
    );
    assert_eq!(
        first
            .report
            .mutant("src/weight.ts", "ArrowFunction", "undefined")
            .status,
        "Killed"
    );
    assert_eq!(
        first
            .report
            .mutant("src/large.ts", "ArrowFunction", "undefined")
            .status,
        "Killed"
    );
    let report_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(project.path("reports/mutation.json")).unwrap())
            .unwrap();
    let keys: Vec<&str> = report_json["testFiles"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        ["src/weight.spec.ts [large]", "src/weight.spec.ts [small]"]
    );
    let second = project.run(&options);
    assert!(
        second.output.contains("from the cache: the baseline of 2 of 2 test files"),
        "{}",
        second.output
    );
    assert!(
        second.output.contains("0 test files measured"),
        "{}",
        second.output
    );
    assert_eq!(statuses(&second.report), statuses(&first.report));
}

#[test]
fn multi_project_global_setup_in_one_project_does_not_refuse_cache_of_other() {
    let Some(project) = project_of(&[
        PACKAGE,
        LOCKFILE,
        ("src/val.ts", "export const val = (x: number) => x + 1;"),
        (
            "src/val.spec.ts",
            "import { expect, it } from 'vitest';
             import { val } from './val';
             it('adds one', () => { expect(val(1)).toBe(2); });",
        ),
        ("src/global.ts", "export default () => {};"),
        (
            "vitest.config.ts",
            "export default { test: { projects: [
               { test: { name: 'plain', include: ['src/*.spec.ts'] } },
               { test: { name: 'with-global', include: ['src/*.spec.ts'], globalSetup: ['./src/global.ts'] } },
             ] } };",
        ),
    ]) else {
        return;
    };
    fs::create_dir(project.path("reports")).unwrap();
    let options = [STOCK.as_slice(), &["--mutate", "src/val.ts"]].concat();
    project.run(&options);
    let second = project.run(&options);
    assert!(
        second.output.contains("from the cache: the baseline of 1 of 2 test files"),
        "{}",
        second.output
    );
    assert!(
        second.output.contains("1 test files measured"),
        "{}",
        second.output
    );
    assert!(
        second
            .output
            .contains("1 test files are not in the cache: vitest runs a global setup file"),
        "{}",
        second.output
    );
}
