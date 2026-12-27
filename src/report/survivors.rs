use std::collections::BTreeMap;
use std::num::NonZeroU32;

use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

use crate::modules::manifest::ModuleId;
use crate::mutants::id::MutantId;
use crate::report::document::ReportedStatus;
use crate::report::position::{Position, SourceLines};
use crate::report::results::RunResults;
use crate::report::score::StatusCounts;
use crate::verdict::Coverage;

const LONGEST_SHOWN_CODE: usize = 120;

pub struct SurvivorReport<'r> {
    pub counts: StatusCounts,
    pub survivors: Vec<Survivor<'r>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Survivor<'r> {
    pub id: NonZeroU32,
    pub status: ReportedStatus,
    pub file: &'r str,
    #[serde(flatten)]
    pub start: Position,
    pub mutator: &'r str,
    pub original: &'r str,
    pub replacement: &'r str,
    pub covered_by_files: Vec<&'r str>,
}

impl Serialize for SurvivorReport<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut report = serializer.serialize_struct("SurvivorReport", 3)?;
        report.serialize_field("score", &self.counts.score().percent())?;
        report.serialize_field("counts", &self.counts)?;
        report.serialize_field("survivors", &self.survivors)?;
        report.end()
    }
}

impl<'r> SurvivorReport<'r> {
    pub fn new(results: &'r RunResults, source_of: impl Fn(&ModuleId) -> &'r str) -> Self {
        let mut lines_by_module: BTreeMap<&ModuleId, SourceLines<'r>> = BTreeMap::new();
        let survivors = results
            .manifest
            .mutants
            .iter()
            .filter_map(|record| {
                let mutant = MutantId(record.id);
                let status = ReportedStatus::from(results.statuses.get(&mutant)?);
                if !matches!(
                    status,
                    ReportedStatus::Survived | ReportedStatus::NoCoverage
                ) {
                    return None;
                }
                let source = source_of(&record.module);
                let lines = lines_by_module
                    .entry(&record.module)
                    .or_insert_with(|| SourceLines::new(source));
                let covered_by_files = match &results.coverage[&mutant] {
                    Coverage::Needed(files) => files
                        .iter()
                        .map(|(file, _)| results.test_file_path(file))
                        .collect(),
                    Coverage::NotReached | Coverage::NeverDiffers => vec![],
                };
                Some(Survivor {
                    id: record.id,
                    status,
                    file: results.path_in_project(record.module.path()),
                    start: lines.position(record.start_byte),
                    mutator: &record.mutator,
                    original: &source[record.start_byte as usize..record.end_byte as usize],
                    replacement: &record.replacement,
                    covered_by_files,
                })
            })
            .collect();
        Self {
            counts: results
                .statuses
                .values()
                .map(ReportedStatus::from)
                .collect(),
            survivors,
        }
    }
}

impl Survivor<'_> {
    pub fn covered_by(&self) -> String {
        if !self.covered_by_files.is_empty() {
            self.covered_by_files.join(", ")
        } else if self.status == ReportedStatus::Survived {
            "none, same value in each test".into()
        } else {
            "none".into()
        }
    }
}

pub fn code_on_one_line(code: &str) -> String {
    let line = if code.contains(['\n', '\r']) {
        code.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        code.into()
    };
    match line.char_indices().nth(LONGEST_SHOWN_CODE) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}
