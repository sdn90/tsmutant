use std::process::Command;

use crate::project::{FinishedRun, Project, corpus};

const TWO_FUNCTIONS: &str = "export const isAdult = (age: number) => age >= 18;
export const isChild = (age: number) => age < 13;
";

fn git(project: &Project, arguments: &[&str]) {
    let output = Command::new("git")
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(arguments)
        .current_dir(project.path(""))
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
}

fn committed_project() -> Option<Project> {
    let project = Project::with_dependencies_of(&corpus()?);
    for (name, text) in [
        ("package.json", r#"{ "type": "module" }"#),
        ("package-lock.json", r#"{ "lockfileVersion": 3 }"#),
        (".gitignore", "node_modules\nreports\n"),
        ("src/age.ts", TWO_FUNCTIONS),
        (
            "src/age.spec.ts",
            "import { expect, it } from 'vitest';
             import * as ages from './age';
             it('has answers', () => {
               for (const answer of Object.values(ages)) expect(answer(18)).toBeTypeOf('boolean');
             });",
        ),
    ] {
        project.write(name, text);
    }
    git(&project, &["init", "--quiet"]);
    git(&project, &["add", "."]);
    git(&project, &["commit", "--quiet", "--message", "first"]);
    Some(project)
}

fn places(run: &FinishedRun) -> Vec<(&str, u32)> {
    let mut places: Vec<_> = run
        .report
        .files
        .iter()
        .flat_map(|(file, source)| {
            let mutants = source.mutants.iter();
            mutants.map(|mutant| (file.as_str(), mutant.location.start.line))
        })
        .collect();
    places.dedup();
    places
}

#[test]
fn a_changed_line_gives_the_mutants_on_that_line_with_their_statuses() {
    let Some(project) = committed_project() else {
        return;
    };
    let changed = TWO_FUNCTIONS.replace("< 13", "< 14");
    project.write("src/age.ts", &changed);
    let part = project.run(&["--diff", "HEAD"]);
    assert_eq!(places(&part), [("src/age.ts", 2)]);
    assert_eq!(part.report.config["changedLines"]["since"], "HEAD");
    assert!(
        part.output.contains("covers only a part of the"),
        "{}",
        part.output
    );

    let all = project.run(&["--no-cache"]);
    assert_eq!(places(&all), [("src/age.ts", 1), ("src/age.ts", 2)]);
    let on_second_line: Vec<_> = all.report.files["src/age.ts"]
        .mutants
        .iter()
        .filter(|mutant| mutant.location.start.line == 2)
        .collect();
    let in_part: Vec<_> = part.report.files["src/age.ts"].mutants.iter().collect();
    assert_eq!(in_part, on_second_line);
}

#[test]
fn a_run_of_all_mutants_after_a_part_equals_a_run_with_no_cache() {
    let Some(project) = committed_project() else {
        return;
    };
    project.write("src/age.ts", &TWO_FUNCTIONS.replace("< 13", "< 14"));
    project.run(&["--diff", "HEAD"]);
    let after_part = project.run(&[]);
    assert!(
        after_part
            .output
            .contains("the baseline of 1 of 1 test files"),
        "{}",
        after_part.output
    );
    let fresh = project.run(&["--no-cache"]);
    assert_eq!(after_part.report.files, fresh.report.files);
}

#[test]
fn new_files_have_all_their_mutants_and_mutate_still_selects() {
    let Some(project) = committed_project() else {
        return;
    };
    let new = "export const add = (a: number) => a + 1;
export const subtract = (a: number) => a - 1;
";
    project.write("src/not added é.ts", new);
    project.write("src/added.ts", new);
    git(&project, &["add", "src/added.ts"]);
    let run = project.run(&["--diff", "HEAD"]);
    assert_eq!(
        places(&run),
        [
            ("src/added.ts", 1),
            ("src/added.ts", 2),
            ("src/not added é.ts", 1),
            ("src/not added é.ts", 2)
        ]
    );
    let selected = project.run(&["--diff", "HEAD", "--mutate", "src/a*.ts"]);
    assert_eq!(
        places(&selected),
        [("src/added.ts", 1), ("src/added.ts", 2)]
    );
}

#[test]
fn no_change_gives_no_mutants_and_says_so() {
    let Some(project) = committed_project() else {
        return;
    };
    let run = project.run(&["--diff", "HEAD"]);
    assert_eq!(places(&run), []);
    assert!(
        run.output
            .contains("0 mutants\nno mutant is in a line that differs from HEAD"),
        "{}",
        run.output
    );
    assert!(run.output.contains(" 0 worker starts"), "{}", run.output);
}

#[test]
fn a_missing_repository_and_an_unknown_revision_are_errors() {
    let Some(project) = committed_project() else {
        return;
    };
    let errors = |revision: &str| {
        let output = project
            .command(&["--diff", revision])
            .env(
                "GIT_CEILING_DIRECTORIES",
                project.path("").parent().unwrap(),
            )
            .output()
            .unwrap();
        assert!(!output.status.success());
        String::from_utf8(output.stderr).unwrap()
    };
    let unknown = errors("no-such-branch");
    assert!(
        unknown.contains("does not know the revision no-such-branch"),
        "{unknown}"
    );
    let option = errors("--output=stolen");
    assert!(!project.path("stolen").exists(), "{option}");
    std::fs::remove_dir_all(project.path(".git")).unwrap();
    let none = errors("HEAD");
    assert!(none.contains("needs a git repository"), "{none}");
}
