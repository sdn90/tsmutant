use std::collections::BTreeSet;
use std::io::{Write, stderr};

use oxc::allocator::Allocator;
use serde_json::Value;

use crate::mutants::site::{Mutator, RemovalKind, SiteKind};
use crate::mutants::tests::behaviour_cases::CASES;
use crate::mutants::tests::input_cases::{INPUT_CASES, INPUT_VALUES};
use crate::mutants::tests::node::{Fixture, Mode, Report, compare_builds, compare_builds_after};
use crate::mutants::tests::sources::{parse_as, sites};

const NO_INPUT: &str = "undefined";

fn plain_fixtures() -> Vec<Fixture<'static>> {
    let inputs = vec![NO_INPUT.to_owned()];
    CASES
        .iter()
        .map(|&(name, mode, source)| Fixture {
            name,
            mode,
            source: source.into(),
            inputs: inputs.clone(),
        })
        .collect()
}

fn input_fixtures() -> Vec<Fixture<'static>> {
    let inputs: Vec<_> = INPUT_VALUES
        .iter()
        .flat_map(|x| INPUT_VALUES.iter().map(move |y| format!("[{x}, {y}]")))
        .collect();
    INPUT_CASES
        .iter()
        .map(|&(name, source)| Fixture {
            name,
            mode: Mode::Strict,
            source: format!("const [x, y] = input; {source}"),
            inputs: inputs.clone(),
        })
        .collect()
}

fn total(reports: &[Report], count: impl Fn(&Report) -> u64) -> u64 {
    reports.iter().map(count).sum()
}

fn assert_no_violation(name: &str, reports: &[Report]) {
    let violations: Vec<_> = reports
        .iter()
        .flat_map(|report| &report.violations)
        .collect();
    let _ = writeln!(
        stderr(),
        "{name}: {} mutants, {} evaluated runs, {} of them with no difference, {} violations",
        total(reports, |report| report.mutants),
        total(reports, |report| report.reached),
        total(reports, |report| report.equal_value),
        violations.len()
    );
    let shown: Vec<_> = violations
        .iter()
        .take(5)
        .map(|text| text.as_str())
        .collect();
    assert!(violations.is_empty(), "{}", shown.join("\n\n"));
}

#[test]
fn builds_behave_as_the_original_and_as_the_reference_mutants() {
    let reports = compare_builds(&plain_fixtures());
    assert_no_violation("behaviour", &reports);
    let mutants = total(&reports, |report| report.mutants);
    let unnoticed = total(&reports, |report| report.unnoticed.len() as u64);
    assert!(
        unnoticed * 5 < mutants,
        "the cases notice too few mutants: {unnoticed} missed"
    );
}

#[test]
fn a_mutant_with_no_recorded_difference_gives_the_original_result() {
    let reports = compare_builds(&input_fixtures());
    assert_no_violation("equal values", &reports);
    let equal = total(&reports, |report| report.equal_value);
    assert!(equal * 10 > total(&reports, |report| report.reached));
    assert!(
        reports
            .iter()
            .all(|report| report.reached > report.equal_value)
    );
}

#[test]
fn the_comparison_reports_a_wrong_mutant_build() {
    let reports = compare_builds_after(&plain_fixtures(), |request| {
        request["mutant"] = request["original"].clone();
    });
    for report in &reports {
        let noticed = report.mutants - report.unnoticed.len() as u64;
        assert_eq!(
            report.violations.is_empty(),
            noticed == 0,
            "{}",
            report.name
        );
    }
}

#[test]
fn the_comparison_reports_a_missing_record() {
    let reports = compare_builds_after(&input_fixtures(), |request: &mut Value| {
        request["inputs"]
            .as_array_mut()
            .unwrap()
            .truncate(INPUT_VALUES.len() * 3);
        request["baseline"] = request["original"].clone();
    });
    assert!(reports.iter().all(|report| !report.violations.is_empty()));
}

#[test]
fn the_cases_cover_each_site_kind_and_each_mutator() {
    let mut kinds = BTreeSet::new();
    let mut mutators = BTreeSet::new();
    for (_, mode, source) in CASES {
        let arena = Allocator::default();
        for mutant in sites(&arena, &parse_as(&arena, source, *mode != Mode::Sloppy)).mutants {
            kinds.insert(mutant.site);
            mutators.insert(mutant.mutator);
        }
    }
    let every_kind = [
        SiteKind::Value,
        SiteKind::ChainRoot,
        SiteKind::ArrowBody,
        SiteKind::Removal(RemovalKind::FunctionBody),
        SiteKind::Removal(RemovalKind::Block),
        SiteKind::Removal(RemovalKind::Statement),
        SiteKind::Removal(RemovalKind::CaseBody),
        SiteKind::Removal(RemovalKind::AbsentLoopTest),
    ];
    assert_eq!(kinds, BTreeSet::from(every_kind));
    assert_eq!(mutators.first(), Some(&Mutator::ArithmeticOperator));
    assert_eq!(mutators.len(), Mutator::UpdateOperator as usize + 1);
}

#[test]
fn unified_build_avoids_exponential_blowup_on_nested_binary_expressions() {
    use crate::mutants::instrument::unified_build;
    let mut expr = String::from("x");
    for n in 1..=30 {
        expr = format!("({expr} + {n})");
    }
    let source = format!("export const deep = (x: number) => {expr};");
    let arena = Allocator::default();
    let program = parse_as(&arena, &source, true);
    let table = sites(&arena, &program);
    let built = unified_build(&arena, &program, &table);
    let printed = crate::mutants::source::print(&built);
    assert!(printed.len() < 50_000, "unexpected size: {}", printed.len());
    let reports = compare_builds(&[Fixture {
        name: "deep binary",
        mode: Mode::Module,
        source: format!("const x = input; {expr};"),
        inputs: vec!["0".into(), "7".into()],
    }]);
    assert_no_violation("deep binary", &reports);
}
