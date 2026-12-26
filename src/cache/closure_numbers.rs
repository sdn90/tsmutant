use std::collections::BTreeMap;
use std::num::NonZeroU32;

use crate::modules::closure::ImportClosure;
use crate::modules::manifest::{ModuleId, MutantRange};
use crate::mutants::id::MutantId;

pub struct ClosureNumbers(Vec<MutantRange>);

impl ClosureNumbers {
    pub fn new(closure: &ImportClosure, ranges: &BTreeMap<&ModuleId, MutantRange>) -> Self {
        let in_closure = closure.modules.iter().filter_map(|id| ranges.get(id));
        Self(in_closure.copied().collect())
    }

    pub fn in_closure(&self, MutantId(mutant): MutantId) -> Option<MutantId> {
        let mut before = 0;
        for range in &self.0 {
            if let Some(offset) = mutant.get().checked_sub(range.first.get())
                && offset < range.count.get()
            {
                return NonZeroU32::new(before + offset + 1).map(MutantId);
            }
            before += range.count.get();
        }
        None
    }

    pub fn in_project(&self, MutantId(number): MutantId) -> Option<MutantId> {
        let mut offset = number.get() - 1;
        for range in &self.0 {
            if offset < range.count.get() {
                return range.first.checked_add(offset).map(MutantId);
            }
            offset -= range.count.get();
        }
        None
    }
}
