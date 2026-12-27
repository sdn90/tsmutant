use std::fmt::{self, Display, Formatter};

use crate::report::position::Position;
use crate::report::survivors::{SurvivorReport, code_on_one_line};

pub struct Compact<'s>(pub &'s SurvivorReport<'s>);

impl Display for Compact<'_> {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        writeln!(out, "{}", self.0.counts)?;
        for survivor in &self.0.survivors {
            let Position { line, column } = survivor.start;
            writeln!(
                out,
                "{} {:?} {}:{line}:{column} {} `{}` -> `{}` covered by: {}",
                survivor.id,
                survivor.status,
                survivor.file,
                survivor.mutator,
                code_on_one_line(survivor.original),
                code_on_one_line(survivor.replacement),
                survivor.covered_by()
            )?;
        }
        Ok(())
    }
}
