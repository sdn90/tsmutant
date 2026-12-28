use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::baseline::file::Baseline;
use crate::baseline::routes::{RoutedBaseline, StockFiles};
use crate::modules::manifest::{Manifest, ModuleId, MutantRecord, SpecIdentity, TestFileRecord};
use crate::mutants::id::MutantId;
use crate::report::compact::Compact;
use crate::report::document::ReportedStatus;
use crate::report::github::{AnnotationLevel, GithubAnnotations, path_in_repository};
use crate::report::markdown::Markdown;
use crate::report::position::Position;
use crate::report::results::{MutantScope, RunResults};
use crate::report::survivors::{Survivor, SurvivorReport};
use crate::suite::file::TestFileId;
use crate::verdict::{Coverage, CoveringSet, NeededFiles, RunKey, Selection, Status};

const SOURCE: &str = "let é = 1;\nif (é > 2 || on) {\n  go();\n}\n";

fn module(path: &str) -> ModuleId {
    ModuleId::from_path(&Path::new("/project").join(path)).unwrap()
}

fn needed(files: &[u32]) -> Coverage {
    let files = files
        .iter()
        .map(|&file| (TestFileId(file), CoveringSet::Whole));
    Coverage::Needed(NeededFiles::new(files.collect()).unwrap())
}

fn results() -> RunResults {
    let witness = |mutant| RunKey {
        mutant,
        file: TestFileId(0),
        selection: Selection::Whole,
    };
    let mutant = |number| MutantId(NonZeroU32::new(number).unwrap());
    let rows = [
        ("é > 2", "é >= 2", needed(&[0, 1]), Status::Survived),
        (
            "é > 2",
            "true",
            needed(&[0]),
            Status::Killed {
                witness: witness(mutant(2)),
            },
        ),
        (
            "{\n  go();\n}",
            "{}",
            Coverage::NotReached,
            Status::NoCoverage,
        ),
        ("on", "false", Coverage::NeverDiffers, Status::Survived),
        (
            "go()",
            "undefined",
            needed(&[1]),
            Status::Timeout {
                witness: witness(mutant(5)),
            },
        ),
    ];
    let mut mutants = vec![];
    let mut coverage = BTreeMap::new();
    let mut statuses = BTreeMap::new();
    for (number, (original, replacement, covering, status)) in (1..).zip(rows) {
        let start = SOURCE.find(original).unwrap();
        mutants.push(MutantRecord {
            id: mutant(number).0,
            module: module("src/a.ts"),
            mutator: "Example".into(),
            start_byte: u32::try_from(start).unwrap(),
            end_byte: u32::try_from(start + original.len()).unwrap(),
            replacement: replacement.into(),
        });
        coverage.insert(mutant(number), covering);
        statuses.insert(mutant(number), status);
    }
    mutants.push(MutantRecord {
        id: mutant(6).0,
        ..mutants[0].clone()
    });
    let baseline = Baseline {
        measured: BTreeMap::new(),
        excluded: BTreeMap::new(),
        interrupted: Default::default(),
        observed: BTreeMap::new(),
    };
    RunResults {
        scope: MutantScope {
            changed_since: None,
            chosen: None,
            mutants_in_all_lines: 6,
        },
        manifest: Manifest {
            root: "/project".into(),
            modules: vec![],
            test_files: (0..)
                .zip(["tests/a.test.ts", "tests/b.test.ts"])
                .map(|(id, path)| TestFileRecord {
                    id,
                    module: module(path),
                    spec: None,
                })
                .collect(),
            setup_files: vec![],
            mutants,
            modules_using_switch_name: vec![],
        },
        test_file_labels: vec!["tests/a.test.ts".into(), "tests/b.test.ts".into()],
        baseline: RoutedBaseline::new(baseline, StockFiles::default()),
        coverage,
        statuses,
        closed: BTreeMap::new(),
        selections: BTreeMap::new(),
    }
}

fn one_survivor<'s>(original: &'s str, replacement: &'s str) -> SurvivorReport<'s> {
    SurvivorReport {
        counts: [ReportedStatus::Survived].into_iter().collect(),
        survivors: vec![Survivor {
            id: NonZeroU32::MIN,
            status: ReportedStatus::Survived,
            file: "src/a,b.ts",
            start: Position { line: 3, column: 5 },
            mutator: "Example",
            original,
            replacement,
            covered_by_files: vec!["tests/a.test.ts"],
        }],
    }
}

fn github(report: &SurvivorReport<'_>, level: AnnotationLevel, project: &str) -> String {
    GithubAnnotations {
        report,
        level,
        project_in_repository: PathBuf::from(project),
    }
    .to_string()
}

#[test]
fn compact_shows_one_line_for_each_undetected_mutant_that_ran() {
    let results = results();
    let report = SurvivorReport::new(&results, |_| SOURCE);
    assert_eq!(
        Compact(&report).to_string(),
        "\
mutation score 40.00%: 1 Killed, 1 Timeout, 2 Survived, 1 NoCoverage
1 Survived src/a.ts:2:5 Example `é > 2` -> `é >= 2` covered by: tests/a.test.ts, tests/b.test.ts
3 NoCoverage src/a.ts:2:18 Example `{ go(); }` -> `{}` covered by: none
4 Survived src/a.ts:2:14 Example `on` -> `false` covered by: none, same value in each test
"
    );
}

#[test]
fn json_keeps_the_exact_code_of_each_undetected_mutant() {
    let results = results();
    let report = SurvivorReport::new(&results, |_| SOURCE);
    let value: Value = serde_json::to_value(&report).unwrap();
    assert_eq!(value["score"], json!(40.0));
    assert_eq!(
        value["counts"],
        json!({
            "killed": 1, "timeout": 1, "survived": 2, "noCoverage": 1,
            "compileError": 0, "runtimeError": 0, "ignored": 0, "pending": 0,
        })
    );
    let survivors = value["survivors"].as_array().unwrap();
    assert_eq!(survivors.len(), 3);
    assert_eq!(
        survivors[0],
        json!({
            "id": 1, "status": "Survived", "file": "src/a.ts", "line": 2, "column": 5,
            "mutator": "Example", "original": "é > 2", "replacement": "é >= 2",
            "coveredByFiles": ["tests/a.test.ts", "tests/b.test.ts"],
        })
    );
    assert_eq!(survivors[1]["original"], "{\n  go();\n}");
    assert_eq!(survivors[1]["coveredByFiles"], json!([]));
}

#[test]
fn markdown_has_the_score_the_counts_and_a_row_for_each_undetected_mutant() {
    let results = results();
    let report = SurvivorReport::new(&results, |_| SOURCE);
    assert_eq!(
        Markdown(&report).to_string(),
        "\
## Mutation score: 40.00%

| Status | Mutants |
| --- | ---: |
| Killed | 1 |
| Timeout | 1 |
| Survived | 2 |
| NoCoverage | 1 |

### Mutants that no test detects

| ID | Status | Location | Mutator | Change | Covered by |
| ---: | --- | --- | --- | --- | --- |
| 1 | Survived | `src/a.ts:2:5` | Example | `é > 2` → `é >= 2` | `tests/a.test.ts`, `tests/b.test.ts` |
| 3 | NoCoverage | `src/a.ts:2:18` | Example | `{ go(); }` → `{}` | none |
| 4 | Survived | `src/a.ts:2:14` | Example | `on` → `false` | none, same value in each test |
"
    );
}

#[test]
fn markdown_code_cannot_end_its_cell_or_its_code_span() {
    let text = Markdown(&one_survivor("`a` || b", "")).to_string();
    assert!(text.contains("| `` `a` \\|\\| b `` → _empty_ |"), "{text}");
}

#[test]
fn markdown_without_undetected_mutants_has_no_empty_table() {
    let report = SurvivorReport {
        counts: [ReportedStatus::Killed].into_iter().collect(),
        survivors: vec![],
    };
    let text = Markdown(&report).to_string();
    assert!(text.starts_with("## Mutation score: 100.00%\n"), "{text}");
    assert!(!text.contains("Location"), "{text}");
}

#[test]
fn github_annotations_escape_the_separators_of_workflow_commands() {
    let report = one_survivor("a % b", "a * b");
    assert_eq!(
        github(&report, AnnotationLevel::Warning, ""),
        "\
::warning file=src/a%2Cb.ts,line=3,col=5,title=Survived%3A Example (1)::Mutant Survived: `a %25 b` -> `a * b` (covered by: tests/a.test.ts)
mutation score 0.00%: 0 Killed, 0 Timeout, 1 Survived, 0 NoCoverage
"
    );
}

#[test]
fn github_annotations_are_errors_after_a_failed_gate_and_name_the_file_in_the_repository() {
    let report = one_survivor("a", "b");
    let text = github(&report, AnnotationLevel::Error, "packages/app");
    assert!(
        text.starts_with("::error file=packages/app/src/a%2Cb.ts,"),
        "{text}"
    );
}

#[test]
fn a_project_path_starts_at_the_nearest_repository() {
    let directory = TempDir::new().unwrap();
    let project = directory.path().join("packages/app");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(directory.path().join(".git"), "gitdir: elsewhere").unwrap();
    assert_eq!(path_in_repository(&project), Path::new("packages/app"));
    assert_eq!(path_in_repository(directory.path()), Path::new(""));
}

#[test]
fn long_code_is_cut_between_characters_except_in_json() {
    let long = "é".repeat(5_000);
    let report = one_survivor(&long, "x");
    for text in [
        Compact(&report).to_string(),
        Markdown(&report).to_string(),
        github(&report, AnnotationLevel::Warning, ""),
    ] {
        assert!(text.contains("é…`"), "{text}");
        assert!(text.len() < 1_000, "{}", text.len());
    }
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["survivors"][0]["original"], *long);
}

#[test]
fn multi_project_test_file_labels_disambiguate_shared_paths_only() {
    use crate::report::results::build_test_file_labels;

    let spec = |project: &str, pool: &str, environment: &str| {
        Some(SpecIdentity {
            project: project.into(),
            pool: pool.into(),
            environment: environment.into(),
            config_digest: "abc".into(),
        })
    };
    let records = vec![
        TestFileRecord {
            id: 0,
            module: module("/project/tests/solo.test.ts"),
            spec: spec("only", "forks", "node"),
        },
        TestFileRecord {
            id: 1,
            module: module("/project/tests/weight.test.ts"),
            spec: spec("large", "forks", "node"),
        },
        TestFileRecord {
            id: 2,
            module: module("/project/tests/weight.test.ts"),
            spec: spec("small", "forks", "node"),
        },
        TestFileRecord {
            id: 3,
            module: module("/project/tests/dup.test.ts"),
            spec: spec("same", "forks", "node"),
        },
        TestFileRecord {
            id: 4,
            module: module("/project/tests/dup.test.ts"),
            spec: spec("same", "forks", "jsdom"),
        },
    ];
    let labels = build_test_file_labels(Path::new("/project"), &records);
    assert_eq!(
        labels,
        vec![
            "tests/solo.test.ts",
            "tests/weight.test.ts [large]",
            "tests/weight.test.ts [small]",
            "tests/dup.test.ts [same:forks:node]",
            "tests/dup.test.ts [same:forks:jsdom]",
        ]
    );
}
