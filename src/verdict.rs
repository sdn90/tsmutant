use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::mutants::id::MutantId;
use crate::suite::file::{TestFileId, TestName};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Selection {
    Covering,
    Whole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RunKey {
    pub mutant: MutantId,
    pub file: TestFileId,
    pub selection: Selection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail,
    OverBudget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StoredOutcome {
    Agreed(Outcome),
    Conflict,
}

impl StoredOutcome {
    fn join(self, other: Self) -> Self {
        if self == other { self } else { Self::Conflict }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EvidenceStore {
    outcomes: BTreeMap<RunKey, StoredOutcome>,
}

impl EvidenceStore {
    pub fn record(&mut self, key: RunKey, outcome: Outcome) {
        self.join_outcome(key, StoredOutcome::Agreed(outcome));
    }

    pub fn join(&mut self, other: Self) {
        for (key, stored) in other.outcomes {
            self.join_outcome(key, stored);
        }
    }

    fn join_outcome(&mut self, key: RunKey, incoming: StoredOutcome) {
        self.outcomes
            .entry(key)
            .and_modify(|stored| *stored = stored.join(incoming))
            .or_insert(incoming);
    }

    fn smallest_key_with(&self, mutant: MutantId, outcome: Outcome) -> Option<RunKey> {
        let first = RunKey {
            mutant,
            file: TestFileId(u32::MIN),
            selection: Selection::Covering,
        };
        let last = RunKey {
            mutant,
            file: TestFileId(u32::MAX),
            selection: Selection::Whole,
        };
        self.outcomes
            .range(first..=last)
            .find(|(_, stored)| **stored == StoredOutcome::Agreed(outcome))
            .map(|(key, _)| *key)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CoveringSelection {
    pub file: TestFileId,
    pub tests: Vec<TestName>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoveringSet {
    Whole,
    Subset(Vec<TestName>),
    ReachingOnly(Vec<TestName>),
}

impl CoveringSet {
    pub fn selections(&self) -> &'static [Selection] {
        match self {
            Self::Whole => &[Selection::Whole],
            Self::Subset(_) => &[Selection::Covering, Selection::Whole],
            Self::ReachingOnly(_) => &[Selection::Covering],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeededFiles(BTreeMap<TestFileId, CoveringSet>);

impl NeededFiles {
    pub fn new(files: BTreeMap<TestFileId, CoveringSet>) -> Option<Self> {
        (!files.is_empty()).then_some(Self(files))
    }

    pub fn iter(&self) -> impl Iterator<Item = (TestFileId, &CoveringSet)> {
        self.0.iter().map(|(&file, covering)| (file, covering))
    }

    fn without(&self, unusable: &[&CoveringSelection]) -> Self {
        let usable = |file, covering: &CoveringSet| match covering {
            CoveringSet::Subset(tests) | CoveringSet::ReachingOnly(tests)
                if unusable
                    .iter()
                    .any(|selection| selection.file == file && selection.tests == *tests) =>
            {
                CoveringSet::Whole
            }
            covering => covering.clone(),
        };
        Self(
            self.iter()
                .map(|(file, covering)| (file, usable(file, covering)))
                .collect(),
        )
    }

    fn required_keys(&self, mutant: MutantId) -> impl Iterator<Item = RunKey> {
        self.iter().flat_map(move |(file, covering)| {
            covering.selections().iter().map(move |&selection| RunKey {
                mutant,
                file,
                selection,
            })
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Coverage {
    NotReached,
    NeverDiffers,
    Needed(NeededFiles),
}

impl Coverage {
    pub fn without(&self, unusable: &[&CoveringSelection]) -> Self {
        match self {
            Self::NotReached => Self::NotReached,
            Self::NeverDiffers => Self::NeverDiffers,
            Self::Needed(files) => Self::Needed(files.without(unusable)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncompleteFiles(BTreeSet<TestFileId>);

impl IncompleteFiles {
    pub fn new(files: BTreeSet<TestFileId>) -> Option<Self> {
        (!files.is_empty()).then_some(Self(files))
    }

    pub fn iter(&self) -> impl Iterator<Item = TestFileId> {
        self.0.iter().copied()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Invalid,
    NoCoverage,
    Killed { witness: RunKey },
    Timeout { witness: RunKey },
    Survived,
    NotChecked { incomplete: IncompleteFiles },
    Flaky,
    Pending,
}

pub fn status(
    store: &EvidenceStore,
    mutant: MutantId,
    coverage: &Coverage,
    incomplete: Option<&IncompleteFiles>,
    invalid: bool,
) -> Status {
    let in_measured_files = status_in_measured_files(store, mutant, coverage, invalid);
    match (in_measured_files, incomplete) {
        (Status::Survived | Status::NoCoverage, Some(incomplete)) => Status::NotChecked {
            incomplete: incomplete.clone(),
        },
        (status, _) => status,
    }
}

fn status_in_measured_files(
    store: &EvidenceStore,
    mutant: MutantId,
    coverage: &Coverage,
    invalid: bool,
) -> Status {
    if invalid {
        return Status::Invalid;
    }
    let needed = match coverage {
        Coverage::NotReached => return Status::NoCoverage,
        Coverage::NeverDiffers => return Status::Survived,
        Coverage::Needed(files) => files,
    };
    if let Some(witness) = store.smallest_key_with(mutant, Outcome::Fail) {
        return Status::Killed { witness };
    }
    if let Some(witness) = store.smallest_key_with(mutant, Outcome::OverBudget) {
        return Status::Timeout { witness };
    }
    let required: Vec<Option<&StoredOutcome>> = needed
        .required_keys(mutant)
        .map(|key| store.outcomes.get(&key))
        .collect();
    if required.contains(&Some(&StoredOutcome::Conflict)) {
        Status::Flaky
    } else if required
        .iter()
        .all(|stored| *stored == Some(&StoredOutcome::Agreed(Outcome::Pass)))
    {
        Status::Survived
    } else {
        Status::Pending
    }
}
