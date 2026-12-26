use std::collections::BTreeMap;
use std::fs;
use std::io::{Write, stderr};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

const CORPUS_VARIABLE: &str = "TSMUTANT_CORPUS";

const FILES: [(&str, &str); 16] = [
    (
        "package.json",
        r#"{ "name": "fixture", "type": "module", "exports": "./src/index.ts" }"#,
    ),
    (
        "vitest.config.mjs",
        "export default { test: {
            exclude: ['excluded/**'],
            deps: { optimizer: { ssr: { enabled: true, include: ['fixture'] } } },
        } };",
    ),
    (
        "src/index.ts",
        "export * from './limits'; export * from './count';",
    ),
    (
        "src/limits.ts",
        "export function isBig(value: number): boolean { return value > 10; }",
    ),
    (
        "src/limits.spec.ts",
        "import { describe, expect, test } from 'vitest';
        import { isBig } from './limits';
        describe('limits', () => {
            test('accepts (11+)?', () => expect(isBig(11)).toBe(true));
            test('accepts (11+)? but not 1', () => expect(isBig(1)).toBe(false));
            test('repeated', () => expect(isBig(12)).toBe(true));
            test('repeated', () => expect(isBig(2)).toBe(false));
        });",
    ),
    (
        "src/package.spec.ts",
        "import { expect, test } from 'vitest';
        import { isBig } from 'fixture';
        test('package', () => expect(isBig(1)).toBe(false));",
    ),
    (
        "src/count.ts",
        "export function count(limit: number): number {
            let index = 0;
            while (index < limit) { index++; }
            return index;
        }",
    ),
    (
        "src/count.spec.ts",
        "import { expect, test } from 'vitest';
        import { count } from './count';
        test('count', () => expect(count(3)).toBe(3));",
    ),
    (
        "src/table.ts",
        "export const table = [1, 2];
        if (table.length !== 2) throw new Error('the table is not full');",
    ),
    (
        "src/table.spec.ts",
        "import { expect, test } from 'vitest';
        import { table } from './table';
        test('table', () => expect(table[0]).toBe(1));",
    ),
    (
        "src/leftover.spec.ts",
        "import { existsSync, writeFileSync } from 'node:fs';
        import { expect, test } from 'vitest';
        import './table';
        test('leftover', () => {
            expect(existsSync('leftover.txt')).toBe(false);
            writeFileSync('leftover.txt', '');
        });",
    ),
    (
        "packages/linked/package.json",
        r#"{ "name": "linked", "type": "module", "exports": "./index.ts" }"#,
    ),
    ("packages/linked/index.ts", "export const linked = true;"),
    (
        "src/linked.spec.ts",
        "import { expect, test } from 'vitest';
        import { linked } from 'linked';
        test('linked', () => expect(linked).toBe(true));",
    ),
    (
        "node_modules/dependency/index.spec.ts",
        "import '../../src/table'; throw new Error('not a test of the project');",
    ),
    (
        "excluded/limits.spec.ts",
        "import { isBig } from '../src/limits'; isBig(1);",
    ),
];

pub struct Project {
    directory: TempDir,
}

pub struct Report(pub Value);

impl Project {
    pub fn new() -> Option<Self> {
        let project = Self::with_files(&FILES)?;
        let linked = project.root().join("node_modules/linked");
        symlink("../packages/linked", linked).unwrap();
        Some(project)
    }

    pub fn with_files(files: &[(&str, &str)]) -> Option<Self> {
        let Some(corpus) = std::env::var_os(CORPUS_VARIABLE) else {
            let _ = writeln!(
                stderr(),
                "SKIPPED: set {CORPUS_VARIABLE} to an es-toolkit checkout with node_modules"
            );
            return None;
        };
        let project = Self {
            directory: TempDir::new().unwrap(),
        };
        for (name, text) in files {
            project.write(name, text);
        }
        let dependencies = project.root().join("node_modules");
        fs::create_dir_all(&dependencies).unwrap();
        for name in ["vitest", "happy-dom"] {
            let package = PathBuf::from(&corpus).join("node_modules").join(name);
            symlink(package, dependencies.join(name)).unwrap();
        }
        Some(project)
    }

    pub fn cloudflare_workers() -> Option<Self> {
        let harness = Path::new(env!("CARGO_MANIFEST_DIR")).join("harness");
        let installed = harness.join("node_modules");
        if !installed.join("@cloudflare/vitest-plugin").exists() {
            let _ = writeln!(stderr(), "SKIPPED: run `npm ci` in harness/");
            return None;
        }
        let project = Self {
            directory: TempDir::new().unwrap(),
        };
        let copied = Command::new("cp")
            .arg("-R")
            .arg(harness.join("tests/workers-pool/fixture/."))
            .arg(project.root())
            .status()
            .unwrap();
        assert!(copied.success());
        let dependencies = project.root().join("node_modules");
        fs::create_dir(&dependencies).unwrap();
        for entry in fs::read_dir(installed).unwrap() {
            let entry = entry.unwrap();
            if !entry.file_name().to_string_lossy().starts_with('.') {
                symlink(entry.path(), dependencies.join(entry.file_name())).unwrap();
            }
        }
        Some(project)
    }

    pub fn root(&self) -> PathBuf {
        self.directory.path().canonicalize().unwrap()
    }

    pub fn write(&self, name: &str, text: &str) {
        let path = self.root().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub fn mutant(&self, module: &str, start: &str, replacement: &str) -> String {
        let output = tsmutant(&["mutants", self.root().to_str().unwrap()]);
        let mutants: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
        let path = self.root().join(module);
        let start = fs::read_to_string(&path).unwrap().find(start).unwrap();
        let mut found = mutants.iter().filter(|mutant| {
            mutant["module"] == path.to_str().unwrap()
                && mutant["start"] == start
                && mutant["replacement"] == replacement
        });
        let mutant = found.next().unwrap_or_else(|| panic!("no {replacement}"));
        assert!(found.next().is_none(), "{replacement} is ambiguous");
        mutant["id"].to_string()
    }

    pub fn oracle_command(&self, arguments: &[&str]) -> (Command, PathBuf) {
        let out = self.directory.path().with_extension("jsonl");
        let mut command = Command::new(env!("CARGO_BIN_EXE_tsmutant"));
        command
            .arg("oracle")
            .arg(self.root())
            .arg("--out")
            .arg(&out);
        command.args(arguments);
        (command, out)
    }

    fn oracle(&self, arguments: &[&str]) -> (Output, PathBuf) {
        let (mut command, out) = self.oracle_command(arguments);
        (command.output().unwrap(), out)
    }

    pub fn report(&self, arguments: &[&str]) -> Report {
        let (output, out) = self.oracle(arguments);
        succeeded(&output);
        let report = Report::read(&out);
        fs::remove_file(out).unwrap();
        report
    }

    pub fn oracle_error(&self, arguments: &[&str]) -> String {
        let (output, out) = self.oracle(arguments);
        assert!(!output.status.success());
        assert!(!out.exists());
        String::from_utf8(output.stderr).unwrap()
    }

    pub fn run_report(&self, mutate: &[&str]) -> PathBuf {
        let path = self.directory.path().with_extension("run.json");
        let root = self.root();
        let run = ["run", root.to_str().unwrap()];
        let report = ["--report", path.to_str().unwrap()];
        succeeded(&tsmutant(&[&run[..], &report, mutate].concat()));
        path
    }

    pub fn compare(&self, run: &Path, oracle: &Path, mutate: &[&str]) -> String {
        let root = self.root();
        let compare = ["compare", root.to_str().unwrap()];
        let run = ["--run", run.to_str().unwrap()];
        let oracle = ["--oracle", oracle.to_str().unwrap()];
        succeeded(&tsmutant(&[&compare[..], &run, &oracle, mutate].concat()))
    }

    pub fn state(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        let mut state = BTreeMap::new();
        read_state(&self.root(), &mut state);
        state
    }
}

impl Report {
    pub fn read(path: &Path) -> Self {
        let text = fs::read_to_string(path).unwrap();
        let mut lines = text.lines().map(|line| serde_json::from_str(line).unwrap());
        let mut report: Value = lines.next().unwrap();
        report["mutants"] = lines.collect();
        Self(report)
    }

    pub fn runs(&self, mutant: &str) -> BTreeMap<String, &Value> {
        let mutants = self.0["mutants"].as_array().unwrap();
        let found = mutants
            .iter()
            .find(|entry| entry["id"].as_u64() == mutant.parse().ok());
        let runs = found.unwrap()["runs"].as_array().unwrap();
        runs.iter()
            .map(|run| {
                let path = Path::new(run["testFile"].as_str().unwrap());
                (path.file_name().unwrap().to_str().unwrap().into(), run)
            })
            .collect()
    }

    pub fn results(&self, mutant: &str) -> Vec<(String, &str)> {
        self.runs(mutant)
            .into_iter()
            .map(|(name, run)| (name, run["result"].as_str().unwrap()))
            .collect()
    }
}

fn read_state(directory: &Path, state: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
    for entry in fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            read_state(&entry.path(), state);
        }
        let bytes = kind.is_file().then(|| fs::read(entry.path()).unwrap());
        state.insert(entry.path(), bytes);
    }
}

pub fn succeeded(output: &Output) -> String {
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn tsmutant(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tsmutant"))
        .args(arguments)
        .output()
        .unwrap()
}
