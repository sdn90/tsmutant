use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

use crate::mutants::id::MutantId;
use crate::suite::file::{TestFileId, TestName};

#[derive(Debug, Serialize)]
pub struct Command<'c> {
    pub request: u32,
    #[serde(flatten)]
    pub run: RequestedRun<'c>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum RequestedRun<'c> {
    Baseline { file: TestFileId },
    Evidence(EvidenceRun<'c>),
    EvidenceBatch(EvidenceBatchRun<'c>),
    Visit(VisitRun<'c>),
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceBatchRun<'c> {
    pub file: TestFileId,
    pub mutants: &'c [BatchMutant<'c>],
    pub wall_clock_limit_ms: u64,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchMutant<'c> {
    pub mutant: NonZeroU32,
    pub selection: TestSelection<'c>,
    pub known_failing: &'c [TestName],
    pub step_budget: &'c CountsByTest,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VisitTrial<'c> {
    pub mutant: NonZeroU32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_before: Option<&'c TestName>,
    pub selection: TestSelection<'c>,
    pub step_budget: &'c CountsByTest,
    pub wall_clock_limit_ms: u64,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VisitRun<'c> {
    pub file: TestFileId,
    pub known_failing: &'c [TestName],
    pub trials: &'c [VisitTrial<'c>],
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceRun<'c> {
    pub file: TestFileId,
    pub mutant: Option<NonZeroU32>,
    pub selection: TestSelection<'c>,
    pub known_failing: &'c [TestName],
    pub step_budget: &'c CountsByTest,
    pub timer_budget: &'c CountsByTest,
    pub wall_clock_limit_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CountsByTest {
    pub outside_tests: u64,
    pub tests: BTreeMap<TestName, u64>,
}

impl CountsByTest {
    pub fn outside_tests(count: u64) -> Self {
        Self {
            outside_tests: count,
            tests: BTreeMap::new(),
        }
    }

    pub fn total(&self) -> u64 {
        self.tests
            .values()
            .fold(self.outside_tests, |total, &count| {
                total.saturating_add(count)
            })
    }

    pub fn into_budget(mut self, factor: u64, margin: u64) -> Self {
        for count in self.tests.values_mut() {
            *count = count.saturating_mul(factor);
        }
        self.outside_tests = self
            .outside_tests
            .saturating_mul(factor)
            .saturating_add(margin);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum TestSelection<'c> {
    Whole,
    Tests { tests: &'c [TestName] },
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Reply {
    Ready,
    Baseline(BaselineReply),
    Evidence(EvidenceReply),
    EvidenceBatch(EvidenceBatchReply),
    Visit(VisitReply),
}

impl Reply {
    pub fn process(&self) -> ProcessState {
        match self {
            Self::Ready => ProcessState::Clean,
            Self::Baseline(reply) => reply.process,
            Self::Evidence(reply) => reply.process,
            Self::EvidenceBatch(reply) => reply.process,
            Self::Visit(reply) => reply.process,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObservedInputs {
    #[serde(default)]
    pub env_keys: BTreeSet<String>,
    #[serde(default)]
    pub env_all: bool,
    #[serde(default)]
    pub fs_reads: BTreeSet<String>,
    #[serde(default)]
    pub loaded_native_addon: bool,
    #[serde(default)]
    pub external_effect: Option<String>,
}

impl ObservedInputs {
    pub fn merge(&mut self, other: &Self) {
        self.env_keys.extend(other.env_keys.iter().cloned());
        self.env_all |= other.env_all;
        self.fs_reads.extend(other.fs_reads.iter().cloned());
        self.loaded_native_addon |= other.loaded_native_addon;
        if self.external_effect.is_none() {
            self.external_effect.clone_from(&other.external_effect);
        }
    }
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisitReply {
    pub request: u32,
    pub trials: Vec<VisitTrialReply>,
    pub cpu_ms: f64,
    pub idle_ms: f64,
    pub load_ms: f64,
    pub wall_ms: f64,
    pub process: ProcessState,
    #[serde(default)]
    pub observed: Option<Box<ObservedInputs>>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisitTrialReply {
    pub mutant: NonZeroU32,
    pub outcome: VisitTrialOutcome,
    pub steps: u64,
    pub wall_ms: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum VisitTrialOutcome {
    NeedsSeparateLoad {
        #[allow(dead_code)]
        kind: NeedsSeparateLoadKind,
        #[allow(dead_code)]
        reason: String,
    },
    Evidence(EvidenceOutcome),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NeedsSeparateLoadKind {
    NeedsSeparateLoad,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BaselineReply {
    pub request: u32,
    pub outcome: BaselineOutcome,
    pub cpu_ms: f64,
    pub idle_ms: f64,
    pub load_ms: f64,
    pub wall_ms: f64,
    pub process: ProcessState,
    #[serde(default)]
    pub observed: Option<Box<ObservedInputs>>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum BaselineOutcome {
    Completed(CompletedBaseline),
    Unsupported { reason: String },
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletedBaseline {
    pub tests: Vec<BaselineTest>,
    pub outside_tests: Reach,
    pub concurrent_groups: Vec<Vec<TestName>>,
    pub file_errors: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct BaselineTest {
    pub id: TestName,
    #[serde(flatten)]
    pub result: BaselineTestResult,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(
    tag = "outcome",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum BaselineTestResult {
    Skipped,
    Passed {
        wall_ms: f64,
        #[serde(flatten)]
        reach: Reach,
    },
    Failed {
        failed_in: FailedPart,
        message: String,
        wall_ms: f64,
        #[serde(flatten)]
        reach: Reach,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FailedPart {
    Body,
    OutsideBody,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reach {
    pub reached: Vec<NonZeroU32>,
    pub differing: Vec<NonZeroU32>,
    #[serde(default)]
    pub deferred: Vec<NonZeroU32>,
    pub steps: u64,
    pub evaluations: u64,
    pub timers: u64,
    pub is_time_sensitive: bool,
}

impl Reach {
    pub fn is_same_path_as(&self, other: &Self) -> bool {
        self.reached == other.reached
            && self.differing == other.differing
            && self.deferred == other.deferred
            && self.steps == other.steps
    }

    pub fn renumbered(self, number: impl Fn(MutantId) -> Option<MutantId>) -> Option<Self> {
        let renumbered = |mutants: Vec<NonZeroU32>| -> Option<Vec<NonZeroU32>> {
            mutants
                .into_iter()
                .map(|mutant| Some(number(MutantId(mutant))?.0))
                .collect()
        };
        Some(Self {
            reached: renumbered(self.reached)?,
            differing: renumbered(self.differing)?,
            deferred: renumbered(self.deferred)?,
            ..self
        })
    }

    pub fn widen_to(&mut self, other: &Self) {
        for (mutants, others) in [
            (&mut self.reached, &other.reached),
            (&mut self.differing, &other.differing),
            (&mut self.deferred, &other.deferred),
        ] {
            mutants.extend_from_slice(others);
            mutants.sort_unstable();
            mutants.dedup();
        }
        self.steps = self.steps.max(other.steps);
        self.evaluations = self.evaluations.max(other.evaluations);
        self.timers = self.timers.max(other.timers);
        self.is_time_sensitive |= other.is_time_sensitive;
    }
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceReply {
    pub request: u32,
    pub outcome: EvidenceOutcome,
    pub steps: u64,
    pub timers: u64,
    pub cpu_ms: f64,
    pub idle_ms: f64,
    pub load_ms: f64,
    pub wall_ms: f64,
    pub process: ProcessState,
    #[serde(default)]
    pub observed: Option<Box<ObservedInputs>>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceBatchReply {
    pub request: u32,
    pub results: Vec<BatchMutantResult>,
    pub cpu_ms: f64,
    pub idle_ms: f64,
    pub load_ms: f64,
    pub wall_ms: f64,
    pub process: ProcessState,
    #[serde(default)]
    pub observed: Option<Box<ObservedInputs>>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchMutantResult {
    pub mutant: NonZeroU32,
    pub outcome: Option<EvidenceOutcome>,
    pub steps: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum EvidenceOutcome {
    Passed,
    Failed {
        test: Option<TestName>,
        message: String,
    },
    OverBudget {
        limit: RunLimit,
    },
    MissingTests {
        tests: Vec<TestName>,
    },
    Unsupported {
        reason: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunLimit {
    Steps,
    Timers,
    WallClock,
    NoProgress,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ProcessState {
    Clean,
    Dirty,
}
