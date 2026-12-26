use std::collections::BTreeMap;
use std::fs;
use std::io::{Write, stderr};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Instant;

use oxc::allocator::Allocator;
use oxc::span::ContentEq;

use crate::mutants::fold::fold;
use crate::mutants::instrument::{baseline_build, mutant_build};
use crate::mutants::reference::reference_mutant;
use crate::mutants::site::Mutator;
use crate::mutants::source;
use crate::mutants::tests::report_text::differences_from_references;
use crate::mutants::tests::reshaping::equal_as_printed;
use crate::mutants::tests::sources::{early_errors, parse, sites, try_parse};
use crate::mutants::tests::typescript::{
    differences_after_operand_casts, differences_with_comments,
};

const CORPUS_VARIABLE: &str = "TSMUTANT_CORPUS";

fn typescript_files(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("the corpus directory is readable") {
        let path = entry.expect("a corpus entry is readable").path();
        if path.is_dir() {
            typescript_files(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "ts") {
            found.push(path);
        }
    }
}

fn corpus_files() -> Option<Vec<PathBuf>> {
    let Some(root) = std::env::var_os(CORPUS_VARIABLE) else {
        let _ = writeln!(
            stderr(),
            "SKIPPED: set {CORPUS_VARIABLE} to an es-toolkit checkout"
        );
        return None;
    };
    let mut files = vec![];
    typescript_files(&Path::new(&root).join("src"), &mut files);
    files.sort();
    assert!(
        files.len() > 1000,
        "{CORPUS_VARIABLE} does not hold the es-toolkit corpus"
    );
    Some(files)
}

fn check_each_file(name: &str, check: impl Fn(&str) -> (usize, Vec<String>) + Sync) {
    let Some(files) = corpus_files() else { return };
    let started = Instant::now();
    let next = AtomicUsize::new(0);
    let checked = AtomicUsize::new(0);
    let failures = Mutex::new(vec![]);
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism()
            .map_or(1, usize::from)
            .div_ceil(2)
        {
            scope.spawn(|| {
                while let Some(path) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let text = fs::read_to_string(path).expect("a corpus file is readable");
                    let (count, failed) = check(&text);
                    checked.fetch_add(count, Ordering::Relaxed);
                    let failed = failed.iter().map(|failure| format!("{path:?}: {failure}"));
                    failures.lock().unwrap().extend(failed);
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    let summary = format!(
        "{name}: {} files, {} checks, {} failures, {:.1} s",
        files.len(),
        checked.into_inner(),
        failures.len(),
        started.elapsed().as_secs_f64()
    );
    let _ = writeln!(stderr(), "{summary}");
    assert!(
        failures.is_empty(),
        "{summary}\n{}",
        failures[..failures.len().min(5)].join("\n")
    );
}

#[test]
fn folded_mutant_build_equals_the_reference_mutant() {
    check_each_file("fold", |text| {
        let arena = Allocator::default();
        let original = parse(&arena, text);
        let table = sites(&arena, &original);
        let build = mutant_build(&arena, &original, &table);
        let mut failures = vec![];
        if !fold(&arena, &build, None).content_eq(&original) {
            failures.push("fold to no mutant differs from the original".into());
        }
        for mutant in &table.mutants {
            let scratch = Allocator::default();
            let folded = fold(&scratch, &build, Some(mutant.id));
            let Some(reference) = reference_mutant(&scratch, &original, &table, mutant.id) else {
                failures.push(format!("the reference finds no node for {mutant:?}"));
                continue;
            };
            if !folded.content_eq(&reference) {
                failures.push(format!("fold differs from the reference for {mutant:?}"));
            }
            if folded.content_eq(&original) {
                failures.push(format!(
                    "control: the mutant equals the original for {mutant:?}"
                ));
            }
        }
        (table.mutants.len(), failures)
    });
}

#[test]
fn reported_text_parses_to_the_reference_mutant() {
    check_each_file("report text", differences_from_references);
}

#[test]
fn both_builds_print_to_valid_programs() {
    check_each_file("builds", |text| {
        let arena = Allocator::default();
        let original = parse(&arena, text);
        let table = sites(&arena, &original);
        let mut failures = vec![];
        for (name, build) in [
            ("mutant build", mutant_build(&arena, &original, &table)),
            ("baseline build", baseline_build(&arena, &original, &table)),
        ] {
            let printed = source::print(&build);
            let scratch = Allocator::default();
            match try_parse(&scratch, &printed) {
                Ok(reparsed) if !equal_as_printed(&reparsed, &build) => {
                    failures.push(format!("{name} prints to another tree"));
                }
                Ok(reparsed) => failures.extend(early_errors(&reparsed)),
                Err(error) => failures.push(format!("{name}: {error}")),
            }
        }
        (2, failures)
    });
}

#[test]
fn a_cast_of_each_operand_leaves_the_program_as_it_is() {
    check_each_file("operand casts", differences_after_operand_casts);
}

#[test]
fn comments_leave_both_builds_as_they_are() {
    check_each_file("comments", differences_with_comments);
}

type StrykerCount = usize;
type AddedInsideCasts = usize;
type LeftOut = usize;

const COUNTS: [(Mutator, StrykerCount, AddedInsideCasts, LeftOut); 18] = [
    (Mutator::ArithmeticOperator, 313, 3, 0),
    (Mutator::ArrayDeclaration, 304, 9, 0),
    (Mutator::ArrowFunction, 114, 7, 0),
    (Mutator::AssignmentOperator, 40, 0, 0),
    (Mutator::BitwiseOperator, 104, 0, 0),
    (Mutator::BlockStatement, 2750, 14, 3),
    (Mutator::BooleanLiteral, 516, 4, 0),
    (Mutator::CallExpression, 276, 1, 3),
    (Mutator::ConditionalExpression, 3660, 13, 0),
    (Mutator::EqualityOperator, 1780, 8, 0),
    (Mutator::LogicalOperator, 492, 2, 0),
    (Mutator::MethodExpression, 222, 16, 0),
    (Mutator::ObjectLiteral, 64, 1, 0),
    (Mutator::OptionalChaining, 72, 0, 0),
    (Mutator::Regex, 102, 0, 0),
    (Mutator::StringLiteral, 1452, 2, 0),
    (Mutator::UnaryOperator, 65, 1, 0),
    (Mutator::UpdateOperator, 327, 2, 0),
];

fn is_mutated_by_stryker(path: &Path) -> bool {
    let path = path.to_string_lossy();
    ![".spec.ts", ".test.ts", ".d.ts"]
        .iter()
        .any(|suffix| path.ends_with(suffix))
}

#[test]
fn mutant_counts_differ_from_stryker_only_by_the_known_differences() {
    let Some(files) = corpus_files() else { return };
    let mut counts: BTreeMap<_, usize> = BTreeMap::new();
    for path in files.iter().filter(|path| is_mutated_by_stryker(path)) {
        let text = fs::read_to_string(path).unwrap();
        let arena = Allocator::default();
        for mutant in sites(&arena, &parse(&arena, &text)).mutants {
            *counts.entry(mutant.mutator).or_default() += 1;
        }
    }
    let expected =
        COUNTS.map(|(mutator, stryker, added, left_out)| (mutator, stryker + added - left_out));
    assert_eq!(counts, BTreeMap::from(expected));
}
