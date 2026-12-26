use std::collections::{BTreeMap, BTreeSet};

use crate::modules::manifest::ModuleId;
use crate::oracle::error::OracleError;
use crate::oracle::plan::TestBatch;
use crate::oracle::vitest::Vitest;
use crate::oracle::vitest::outcome::{EndedProcess, FinishedFile};
use crate::oracle::workspace::{ModuleTexts, Workspace};

pub fn run_batch(
    workspace: &mut Workspace<'_>,
    vitest: &Vitest,
    texts: &ModuleTexts,
    batch: &TestBatch,
) -> Result<BTreeMap<ModuleId, FinishedFile>, OracleError> {
    let (all_files, names) = match batch {
        TestBatch::WholeFiles(test_files) => (test_files.clone(), None),
        TestBatch::NamedTests { test_file, names } => {
            (BTreeSet::from([test_file.clone()]), Some(names))
        }
    };
    let mut finished = BTreeMap::new();
    let mut rounds = vec![all_files];
    while let Some(round) = rounds.pop() {
        let results = workspace.with_texts(texts, |workspace| {
            let ended = vitest.run(workspace, &round, names)?;
            Ok(results_of(&round, &ended, workspace))
        })?;
        let undecided: BTreeSet<_> = round
            .into_iter()
            .filter(|test_file| !results.contains_key(test_file))
            .collect();
        if results.is_empty() {
            rounds.extend(undecided.into_iter().map(|file| BTreeSet::from([file])));
        } else if !undecided.is_empty() {
            rounds.push(undecided);
        }
        finished.extend(results);
    }
    Ok(finished)
}

fn results_of(
    round: &BTreeSet<ModuleId>,
    ended: &EndedProcess,
    workspace: &Workspace<'_>,
) -> BTreeMap<ModuleId, FinishedFile> {
    if let (1, Some(test_file)) = (round.len(), round.first()) {
        let result = ended.result_of_only_file(&workspace.path_of(test_file));
        return BTreeMap::from([(test_file.clone(), result)]);
    }
    round
        .iter()
        .filter_map(|test_file| {
            let result = ended.result_of(&workspace.path_of(test_file))?;
            Some((test_file.clone(), result))
        })
        .collect()
}
