use std::num::NonZeroU32;

use proptest::prelude::*;

use super::*;

type Record = (RunKey, Outcome);

const CELLS: [&[Outcome]; 5] = [
    &[],
    &[Outcome::Pass],
    &[Outcome::Fail],
    &[Outcome::OverBudget],
    &[Outcome::Pass, Outcome::Fail],
];

fn mutant(number: u32) -> MutantId {
    MutantId(NonZeroU32::new(number).unwrap())
}

fn key(mutant_number: u32, file: u32, selection: Selection) -> RunKey {
    RunKey {
        mutant: mutant(mutant_number),
        file: TestFileId(file),
        selection,
    }
}

fn subset() -> CoveringSet {
    CoveringSet::Subset(vec!["a test".into()])
}

type FileNeed = (u32, CoveringSet);

fn coverage_of(needed: &[FileNeed]) -> Coverage {
    let files = needed
        .iter()
        .map(|(file, covering)| (TestFileId(*file), covering.clone()))
        .collect();
    NeededFiles::new(files).map_or(Coverage::NotReached, Coverage::Needed)
}

fn incomplete_of(files: &[u32]) -> Option<IncompleteFiles> {
    IncompleteFiles::new(files.iter().copied().map(TestFileId).collect())
}

fn store_of(records: &[Record]) -> EvidenceStore {
    let mut store = EvidenceStore::default();
    for (key, outcome) in records {
        store.record(*key, *outcome);
    }
    store
}

fn joined(mut left: EvidenceStore, right: EvidenceStore) -> EvidenceStore {
    left.join(right);
    left
}

fn one_key_stores() -> Vec<EvidenceStore> {
    CELLS
        .iter()
        .map(|cell| {
            let records: Vec<Record> = cell
                .iter()
                .map(|outcome| (key(1, 0, Selection::Whole), *outcome))
                .collect();
            store_of(&records)
        })
        .collect()
}

#[test]
fn join_is_commutative() {
    let stores = one_key_stores();
    for a in &stores {
        for b in &stores {
            assert_eq!(joined(a.clone(), b.clone()), joined(b.clone(), a.clone()));
        }
    }
}

#[test]
fn join_is_associative() {
    let stores = one_key_stores();
    for a in &stores {
        for b in &stores {
            for c in &stores {
                assert_eq!(
                    joined(joined(a.clone(), b.clone()), c.clone()),
                    joined(a.clone(), joined(b.clone(), c.clone()))
                );
            }
        }
    }
}

#[test]
fn join_is_idempotent() {
    for a in one_key_stores() {
        assert_eq!(joined(a.clone(), a.clone()), a);
    }
}

struct TwoFileCase {
    cells: [&'static [Outcome]; 4],
    needed: Vec<FileNeed>,
}

const TWO_FILE_KEYS: [(u32, Selection); 4] = [
    (0, Selection::Covering),
    (0, Selection::Whole),
    (1, Selection::Covering),
    (1, Selection::Whole),
];

impl TwoFileCase {
    fn status(&self) -> Status {
        self.status_with_incomplete(&[])
    }

    fn status_with_incomplete(&self, incomplete: &[u32]) -> Status {
        let records: Vec<Record> = TWO_FILE_KEYS
            .iter()
            .zip(self.cells)
            .flat_map(|((file, selection), cell)| {
                cell.iter()
                    .map(|outcome| (key(1, *file, *selection), *outcome))
            })
            .collect();
        status(
            &store_of(&records),
            mutant(1),
            &coverage_of(&self.needed),
            incomplete_of(incomplete).as_ref(),
            false,
        )
    }

    fn required_cells(&self) -> Vec<&'static [Outcome]> {
        let mut required = Vec::new();
        for (position, (file, selection)) in TWO_FILE_KEYS.iter().enumerate() {
            let whole = (*file, CoveringSet::Whole);
            let subset = (*file, subset());
            if self.needed.contains(&subset)
                || (self.needed.contains(&whole) && *selection == Selection::Whole)
            {
                required.push(self.cells[position]);
            }
        }
        required
    }
}

fn every_two_file_case() -> Vec<TwoFileCase> {
    let coverings = [None, Some(CoveringSet::Whole), Some(subset())];
    let mut cases = Vec::new();
    for a in CELLS {
        for b in CELLS {
            for c in CELLS {
                for d in CELLS {
                    for first in &coverings {
                        for second in &coverings {
                            let needed = [(0, first), (1, second)]
                                .into_iter()
                                .filter_map(|(file, covering)| Some((file, covering.clone()?)))
                                .collect();
                            cases.push(TwoFileCase {
                                cells: [a, b, c, d],
                                needed,
                            });
                        }
                    }
                }
            }
        }
    }
    cases
}

#[test]
fn survived_needs_every_required_key() {
    for case in every_two_file_case() {
        if case.required_cells().contains(&CELLS[0]) {
            assert_ne!(case.status(), Status::Survived, "{:?}", case.cells);
        }
    }
}

#[test]
fn killed_needs_a_stored_fail() {
    for case in every_two_file_case() {
        if !case.cells.contains(&CELLS[2]) {
            assert!(
                !matches!(case.status(), Status::Killed { .. }),
                "{:?}",
                case.cells
            );
        }
    }
}

#[test]
fn complete_evidence_without_conflict_is_decided() {
    for case in every_two_file_case() {
        let complete = case.required_cells().iter().all(|cell| cell.len() == 1);
        let conflict = case.cells.contains(&CELLS[4]);
        if complete && !conflict {
            assert!(
                !matches!(case.status(), Status::Pending | Status::Flaky),
                "{:?}",
                case.cells
            );
        }
    }
}

fn not_checked(files: &[u32]) -> Status {
    Status::NotChecked {
        incomplete: incomplete_of(files).unwrap(),
    }
}

#[test]
fn an_incomplete_file_changes_only_the_verdicts_without_a_detection() {
    for case in every_two_file_case() {
        let expected = match case.status() {
            Status::Survived | Status::NoCoverage => not_checked(&[5, 7]),
            decided => decided,
        };
        assert_eq!(
            case.status_with_incomplete(&[7, 5]),
            expected,
            "{:?}",
            case.cells
        );
    }
}

#[test]
fn failure_outside_the_needed_files_kills() {
    let outside = key(1, 7, Selection::Whole);
    let store = store_of(&[
        (key(1, 0, Selection::Whole), Outcome::Pass),
        (outside, Outcome::Fail),
    ]);
    assert_eq!(
        status(
            &store,
            mutant(1),
            &coverage_of(&[(0, CoveringSet::Whole)]),
            None,
            false
        ),
        Status::Killed { witness: outside }
    );
}

#[test]
fn evidence_at_the_largest_file_id_counts() {
    let witness = key(1, u32::MAX, Selection::Whole);
    assert_eq!(
        status(
            &store_of(&[(witness, Outcome::Fail)]),
            mutant(1),
            &coverage_of(&[(u32::MAX, CoveringSet::Whole)]),
            None,
            false
        ),
        Status::Killed { witness }
    );
}

#[test]
fn a_mutant_that_needs_no_run_gets_its_status_from_the_coverage_alone() {
    for records in [vec![], vec![(key(1, 0, Selection::Whole), Outcome::Fail)]] {
        let store = store_of(&records);
        for (coverage, expected) in [
            (Coverage::NotReached, Status::NoCoverage),
            (Coverage::NeverDiffers, Status::Survived),
        ] {
            let status = |incomplete: &[u32], invalid| {
                let incomplete = incomplete_of(incomplete);
                status(&store, mutant(1), &coverage, incomplete.as_ref(), invalid)
            };
            assert_eq!(status(&[], false), expected);
            assert_eq!(status(&[], true), Status::Invalid);
            assert_eq!(status(&[4], false), not_checked(&[4]));
            assert_eq!(status(&[4], true), Status::Invalid);
        }
    }
}

#[test]
fn without_an_unusable_selection_only_the_whole_file_with_those_tests_decides() {
    let selection = |file, test: &str| CoveringSelection {
        file: TestFileId(file),
        tests: vec![test.into()],
    };
    let whole_passes = store_of(&[(key(1, 0, Selection::Whole), Outcome::Pass)]);
    let coverage = coverage_of(&[(0, subset())]);
    for (unusable, expected) in [
        (selection(0, "a test"), Status::Survived),
        (selection(0, "other"), Status::Pending),
        (selection(1, "a test"), Status::Pending),
    ] {
        let coverage = coverage.without(&[&unusable]);
        assert_eq!(
            status(&whole_passes, mutant(1), &coverage, None, false),
            expected
        );
    }
}

const FILES: u32 = 3;

fn reference_status(
    records: &[Record],
    mutant_number: u32,
    needed_files: &[FileNeed],
    incomplete: &[u32],
    invalid: bool,
) -> Status {
    let outcomes_at = |wanted: RunKey| -> Vec<Outcome> {
        records
            .iter()
            .filter(|(key, _)| *key == wanted)
            .map(|(_, outcome)| *outcome)
            .collect()
    };
    let only = |wanted: RunKey, expected: Outcome| {
        let outcomes = outcomes_at(wanted);
        !outcomes.is_empty() && outcomes.iter().all(|outcome| *outcome == expected)
    };
    let mixed = |wanted: RunKey| {
        let outcomes = outcomes_at(wanted);
        outcomes.iter().any(|outcome| *outcome != outcomes[0])
    };

    if invalid {
        return Status::Invalid;
    }
    if needed_files.is_empty() {
        return if incomplete.is_empty() {
            Status::NoCoverage
        } else {
            not_checked(incomplete)
        };
    }
    for detection in [Outcome::Fail, Outcome::OverBudget] {
        for file in 0..FILES {
            for selection in [Selection::Covering, Selection::Whole] {
                let witness = key(mutant_number, file, selection);
                if only(witness, detection) {
                    return if detection == Outcome::Fail {
                        Status::Killed { witness }
                    } else {
                        Status::Timeout { witness }
                    };
                }
            }
        }
    }
    let mut all_pass = true;
    let mut any_mixed = false;
    for (file, covering) in needed_files {
        let whole = key(mutant_number, *file, Selection::Whole);
        all_pass &= only(whole, Outcome::Pass);
        any_mixed |= mixed(whole);
        if *covering == subset() {
            let covering = key(mutant_number, *file, Selection::Covering);
            all_pass &= only(covering, Outcome::Pass);
            any_mixed |= mixed(covering);
        }
    }
    match (any_mixed, all_pass) {
        (true, _) => Status::Flaky,
        (false, true) if incomplete.is_empty() => Status::Survived,
        (false, true) => not_checked(incomplete),
        (false, false) => Status::Pending,
    }
}

fn any_records() -> impl Strategy<Value = Vec<Record>> {
    let selection = prop_oneof![Just(Selection::Covering), Just(Selection::Whole)];
    let outcome = prop_oneof![
        8 => Just(Outcome::Pass),
        1 => Just(Outcome::Fail),
        1 => Just(Outcome::OverBudget),
    ];
    let record = (1..=2_u32, 0..FILES, selection, outcome).prop_map(
        |(mutant_number, file, selection, outcome)| (key(mutant_number, file, selection), outcome),
    );
    prop::collection::vec(record, 0..24)
}

fn any_needed() -> impl Strategy<Value = Vec<FileNeed>> {
    let covering = prop_oneof![Just(CoveringSet::Whole), Just(subset())];
    prop::collection::btree_map(0..FILES, covering, 0..4)
        .prop_map(|needed| needed.into_iter().collect())
}

fn any_incomplete() -> impl Strategy<Value = Vec<u32>> {
    prop::sample::subsequence(vec![FILES, FILES + 1], 0..=2)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    #[test]
    fn status_matches_the_reference(
        records in any_records(),
        needed in any_needed(),
        incomplete in any_incomplete(),
        invalid in prop::bool::weighted(0.1),
    ) {
        prop_assert_eq!(
            status(
                &store_of(&records),
                mutant(1),
                &coverage_of(&needed),
                incomplete_of(&incomplete).as_ref(),
                invalid,
            ),
            reference_status(&records, 1, &needed, &incomplete, invalid)
        );
    }

    #[test]
    fn status_ignores_the_order_of_evidence(
        (records, shuffled_records) in any_records()
            .prop_flat_map(|records| (Just(records.clone()), Just(records).prop_shuffle())),
        needed in any_needed(),
    ) {
        let coverage = coverage_of(&needed);
        prop_assert_eq!(
            status(&store_of(&records), mutant(1), &coverage, None, false),
            status(&store_of(&shuffled_records), mutant(1), &coverage, None, false)
        );
    }

    #[test]
    fn joined_worker_stores_equal_one_store(
        first in any_records(),
        second in any_records(),
    ) {
        let together: Vec<Record> = first.iter().chain(&second).copied().collect();
        prop_assert_eq!(joined(store_of(&first), store_of(&second)), store_of(&together));
    }
}
