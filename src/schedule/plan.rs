use std::cmp::Reverse;
use std::collections::{BTreeMap, VecDeque};

use crate::baseline::cost::{RunCost, RunCounts};
use crate::baseline::file::MeasuredFile;
use crate::baseline::relevance::{Relevance, RelevanceOfStockFiles};
use crate::baseline::routes::StockFiles;
use crate::baseline::time_sensitivity::TimeSensitivity;
use crate::mutants::id::MutantId;
use crate::schedule::budget::RunBudget;
use crate::suite::file::{TestFileId, TestName};
use crate::verdict::{CoveringSet, NeededFiles, RunKey, Selection};
use crate::workers::protocol::TestSelection;
use crate::workers::run_loop::RunLoop;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelectedTests {
    Whole,
    Covering(Vec<TestName>),
}

impl SelectedTests {
    pub fn selection(&self) -> Selection {
        match self {
            Self::Whole => Selection::Whole,
            Self::Covering(_) => Selection::Covering,
        }
    }

    pub fn for_worker(&self) -> TestSelection<'_> {
        match self {
            Self::Whole => TestSelection::Whole,
            Self::Covering(tests) => TestSelection::Tests { tests },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedRun {
    pub mutant: MutantId,
    pub file: TestFileId,
    pub run_loop: RunLoop,
    pub tests: SelectedTests,
    pub known_failing: Vec<TestName>,
    pub time_sensitivity: TimeSensitivity,
    pub budget: RunBudget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunPurpose {
    Evidence,
    Confirmation,
    SelectionCheck,
}

impl PlannedRun {
    pub fn active_mutant(&self, purpose: RunPurpose) -> Option<MutantId> {
        match purpose {
            RunPurpose::Evidence | RunPurpose::Confirmation => Some(self.mutant),
            RunPurpose::SelectionCheck => None,
        }
    }

    pub fn key(&self) -> RunKey {
        RunKey {
            mutant: self.mutant,
            file: self.file,
            selection: self.tests.selection(),
        }
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum RunOrder {
    Fast {
        timers: u64,
        reached_mutants: usize,
        steps: u64,
    },
    Stock(Reverse<Relevance>),
}

pub fn plan_runs(
    mutant: MutantId,
    needed: &NeededFiles,
    measured: &BTreeMap<TestFileId, MeasuredFile>,
    stock: &StockFiles,
    relevance: &RelevanceOfStockFiles,
) -> VecDeque<PlannedRun> {
    let mut covering_runs = vec![];
    let mut whole_runs = vec![];
    for (file, covering) in needed.iter() {
        let baseline = &measured[&file];
        let whole = SelectedTests::Whole;
        match covering {
            CoveringSet::Whole => covering_runs.push(BaselineRun::new(file, baseline, whole)),
            CoveringSet::Subset(tests) => {
                let selected = SelectedTests::Covering(tests.clone());
                covering_runs.push(BaselineRun::new(file, baseline, selected));
                whole_runs.push(BaselineRun::new(file, baseline, whole));
            }
            CoveringSet::ReachingOnly(tests) => {
                let selected = SelectedTests::Covering(tests.clone());
                covering_runs.push(BaselineRun::new(file, baseline, selected));
            }
        }
    }
    for runs in [&mut covering_runs, &mut whole_runs] {
        runs.sort_by_key(|run| {
            let order = match stock.run_loop_of(run.file) {
                RunLoop::Fast => RunOrder::Fast {
                    timers: run.cost.timers,
                    reached_mutants: measured[&run.file].reached_mutants(),
                    steps: run.cost.steps,
                },
                RunLoop::Stock => RunOrder::Stock(Reverse(relevance.of(run.file, mutant))),
            };
            (order, run.file)
        });
    }
    covering_runs
        .into_iter()
        .chain(whole_runs)
        .map(|run| PlannedRun {
            mutant,
            file: run.file,
            run_loop: stock.run_loop_of(run.file),
            tests: run.tests,
            known_failing: run.known_failing,
            time_sensitivity: measured[&run.file].time_sensitivity(),
            budget: RunBudget::for_baseline(run.cost.wall, run.counts),
        })
        .collect()
}

struct BaselineRun {
    file: TestFileId,
    tests: SelectedTests,
    known_failing: Vec<TestName>,
    cost: RunCost,
    counts: RunCounts,
}

impl BaselineRun {
    fn new(file: TestFileId, baseline: &MeasuredFile, tests: SelectedTests) -> Self {
        let (cost, counts) = match &tests {
            SelectedTests::Whole => (baseline.cost(), baseline.counts()),
            SelectedTests::Covering(tests) => (baseline.cost_of(tests), baseline.counts_of(tests)),
        };
        let is_selected = |test: &&TestName| match &tests {
            SelectedTests::Whole => true,
            SelectedTests::Covering(tests) => tests.contains(test),
        };
        let known_failures = baseline.known_failures().keys();
        Self {
            file,
            known_failing: known_failures.filter(is_selected).cloned().collect(),
            tests,
            cost,
            counts,
        }
    }
}
