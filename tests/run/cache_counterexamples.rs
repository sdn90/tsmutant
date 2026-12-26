use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use crate::project::{FinishedRun, Project, corpus};
use crate::report::Report;

const AGE: &str = "src/age.ts";
const SOURCE: &str = "export const isAdult = (age: number) => age >= 18;";

fn run_command(command: &mut Command) {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn project(spec: &str) -> Option<Project> {
    let project = Project::with_dependencies_of(&corpus()?);
    project.write("package.json", r#"{ "type": "module" }"#);
    project.write("package-lock.json", r#"{ "lockfileVersion": 3 }"#);
    project.write(AGE, SOURCE);
    project.write(
        "src/age.spec.ts",
        &format!(
            "import {{ expect, it }} from 'vitest';
             import {{ isAdult }} from './age';
             {spec}"
        ),
    );
    Some(project)
}

fn status(run: &FinishedRun) -> &str {
    &run.report
        .mutant(AGE, "EqualityOperator", "age > 18")
        .status
}

fn assert_matches_fresh(project: &Project, variables: &[(&str, &str)], expected: &str) {
    let cached = project.run_with_variables(&[], variables);
    let fresh = project.run_with_variables(&["--no-cache"], variables);
    assert_eq!(status(&fresh), expected, "{}", fresh.output);
    assert_eq!(status(&cached), status(&fresh), "{}", cached.output);
}

#[test]
fn load_env_file_invalidates_a_covering_check() {
    let Some(project) = project(
        "let registered = false;
         it('registers the user', () => { registered = true; });
         it('accepts an adult', () => {
           process.loadEnvFile('rules.env');
           const required = process.env.TSMUTANT_REQUIRE_REGISTRATION === 'yes';
           delete process.env.TSMUTANT_REQUIRE_REGISTRATION;
           if (required) expect(registered).toBe(true);
           expect(isAdult(18) || registered).toBe(true);
         });",
    ) else {
        return;
    };
    project.write("rules.env", "TSMUTANT_REQUIRE_REGISTRATION=no");
    let first = project.run(&[]);
    assert_eq!(status(&first), "Killed");
    let mutant = first.report.mutant(AGE, "EqualityOperator", "age > 18");
    assert_eq!(mutant.witness.as_ref().unwrap().selection, "covering");
    project.write("rules.env", "TSMUTANT_REQUIRE_REGISTRATION=yes");
    let cached = project.run(&[]);
    let fresh = project.run(&["--no-cache"]);
    assert!(
        fresh
            .output
            .contains("1 covering selections checked with no mutant, 1 not usable")
    );
    assert_eq!(status(&fresh), "Survived");
    assert_eq!(status(&cached), status(&fresh), "{}", cached.output);
}

#[test]
fn a_changed_node_preload_excludes_a_test() {
    let Some(project) =
        project("it('accepts an adult', () => { expect(isAdult(globalThis.age)).toBe(true); });")
    else {
        return;
    };
    let options = format!("--require=\"{}\"", project.path("preload.cjs").display());
    let variables = [("NODE_OPTIONS", options.as_str())];
    project.write("preload.cjs", "globalThis.age = 19;");
    assert_eq!(
        status(&project.run_with_variables(&[], &variables)),
        "Survived"
    );
    project.write("preload.cjs", "globalThis.age = 17;");
    assert_matches_fresh(&project, &variables, "Ignored");
}

#[test]
fn a_package_can_observe_an_empty_directory() {
    let Some(project) = project(
        "import exists from 'path-exists';
         it('accepts an adult', () => {
           expect(isAdult(exists.sync('fixtures') ? 18 : 19)).toBe(true);
         });",
    ) else {
        return;
    };
    assert_eq!(status(&project.run(&[])), "Survived");
    fs::create_dir(project.path("fixtures")).unwrap();
    assert_matches_fresh(&project, &[], "Killed");
}

#[test]
fn a_package_can_observe_a_changed_executable_bit() {
    let Some(project) = project(
        "import isexe from 'isexe';
         it('accepts an adult', () => {
           expect(isAdult(isexe.sync('tool') ? 18 : 19)).toBe(true);
         });",
    ) else {
        return;
    };
    project.write("tool", "exit 0");
    assert_eq!(status(&project.run(&[])), "Survived");
    fs::set_permissions(project.path("tool"), fs::Permissions::from_mode(0o755)).unwrap();
    assert_matches_fresh(&project, &[], "Killed");
}

#[test]
fn a_nested_npm_install_changes_a_dependency() {
    let Some(project) = project(
        "import age from 'sample-age';
         it('accepts an adult', () => { expect(isAdult(age)).toBe(true); });",
    ) else {
        return;
    };
    for (version, age) in [(1, 19), (2, 18)] {
        project.write(
            &format!("v{version}/package.json"),
            &format!(r#"{{"name":"sample-age","version":"{version}.0.0"}}"#),
        );
        project.write(
            &format!("v{version}/index.js"),
            &format!("module.exports = {age};"),
        );
    }
    let cache = tempfile::tempdir().unwrap();
    let install = |directory| {
        run_command(
            Command::new("npm")
                .args([
                    "install",
                    "--offline",
                    "--ignore-scripts",
                    "--install-links",
                    "--no-save",
                    "--cache",
                ])
                .arg(cache.path())
                .arg("--prefix")
                .arg(project.path("src"))
                .arg(project.path(directory)),
        );
    };
    install("v1");
    let lock = project.path("src/node_modules/.package-lock.json");
    let before = fs::read(&lock).unwrap();
    assert_eq!(status(&project.run(&[])), "Survived");
    install("v2");
    assert_ne!(fs::read(lock).unwrap(), before);
    assert_matches_fresh(&project, &[], "Killed");
}

#[test]
fn diff_includes_edits_after_a_case_only_rename() {
    let Some(project) =
        project("it('accepts an adult', () => { expect(isAdult(18)).toBe(true); });")
    else {
        return;
    };
    let git = |args: &[&str]| {
        run_command(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=test",
                    "-c",
                    "user.email=test@example.com",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .current_dir(project.path("")),
        );
    };
    git(&["init", "--quiet"]);
    git(&["config", "core.ignorecase", "true"]);
    fs::rename(project.path(AGE), project.path("src/Age.ts")).unwrap();
    project.write("src/Age.ts", &SOURCE.replace("18", "21"));
    git(&["add", "src"]);
    git(&["commit", "--quiet", "--message", "first"]);
    fs::rename(project.path("src/Age.ts"), project.path(AGE)).unwrap();
    project.write(AGE, SOURCE);
    let full = project.run(&["--no-cache"]);
    assert_eq!(status(&full), "Killed");
    let part = project.run(&["--diff", "HEAD"]);
    let fresh = project.run(&["--diff", "HEAD", "--no-cache"]);
    assert_eq!(part.report.files, fresh.report.files);
    let count = |run: &FinishedRun| {
        run.report
            .files
            .get(AGE)
            .map_or(0, |file| file.mutants.len())
    };
    assert_eq!(count(&part), count(&full), "{}", part.output);
}

#[test]
fn environment_order_changes_the_first_match() {
    let Some(project) = project(
        "it('uses the first age', () => {
           const key = Object.keys(process.env).find(k => k.startsWith('OX_SAMPLE_'));
           expect(isAdult(Number(process.env[key]))).toBe(true);
         });",
    ) else {
        return;
    };
    let run = |arguments: &[&str], variables: [&str; 2]| {
        let command = project.command(arguments);
        run_command(
            Command::new("env")
                .args(variables)
                .arg(command.get_program())
                .args(command.get_args()),
        );
        let report = Report::read(&project.path("reports/mutation.json"));
        report
            .mutant(AGE, "EqualityOperator", "age > 18")
            .status
            .clone()
    };
    let a = "OX_SAMPLE_FIRST=19";
    let b = "OX_SAMPLE_SECOND=18";
    assert_eq!(run(&[], [a, b]), "Survived");
    let cached = run(&[], [b, a]);
    let fresh = run(&["--no-cache"], [b, a]);
    assert_eq!(fresh, "Killed");
    assert_eq!(cached, fresh);
}

#[test]
fn excluded_imports_differing_only_in_case() {
    let Some(project) =
        project("it('accepts an adult', () => { expect(isAdult(19)).toBe(true); });")
    else {
        return;
    };
    if !project.path("src/AGE.ts").exists() {
        return;
    }
    project.write("src/sample.ts", "export const sample = 16 + 1;");
    project.write(
        "src/bad.spec.ts",
        "import { it, expect } from 'vitest';
         import { sample } from './sample';
         import { isAdult } from './AGE';
         it('fails', () => { expect(isAdult(sample)).toBe(true); });",
    );
    let cached = project.run(&[]);
    let fresh = project.run(&["--no-cache"]);
    for run in [&cached, &fresh] {
        let known = &run.report.config["knownFailingTests"]["src/bad.spec.ts"]["fails"];
        let message = known.as_str().unwrap();
        assert!(message.contains("expected false to be true"), "{message}");
    }
    assert_eq!([status(&cached), status(&fresh)], ["Ignored"; 2]);
}

#[test]
fn aliased_get_builtin_module_reads_a_file() {
    let Some(project) = project(
        "import { getBuiltinModule as builtin } from 'node:process';
         it('accepts an adult', () => {
           const age = builtin('fs').readFileSync('age.txt', 'utf8');
           expect(isAdult(Number(age))).toBe(true);
         });",
    ) else {
        return;
    };
    project.write("age.txt", "19");
    assert_eq!(status(&project.run(&[])), "Survived");
    project.write("age.txt", "18");
    assert_matches_fresh(&project, &[], "Killed");
}
