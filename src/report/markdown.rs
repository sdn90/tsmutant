use std::fmt::{self, Display, Formatter};

use crate::report::position::Position;
use crate::report::survivors::{SurvivorReport, code_on_one_line};

pub struct Markdown<'s>(pub &'s SurvivorReport<'s>);

impl Display for Markdown<'_> {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        let SurvivorReport { counts, survivors } = self.0;
        writeln!(out, "## Mutation score: {}\n", counts.score())?;
        writeln!(out, "| Status | Mutants |")?;
        writeln!(out, "| --- | ---: |")?;
        for (status, count) in counts.shown() {
            writeln!(out, "| {status:?} | {count} |")?;
        }
        if survivors.is_empty() {
            return Ok(());
        }
        writeln!(out, "\n### Mutants that no test detects\n")?;
        writeln!(
            out,
            "| ID | Status | Location | Mutator | Change | Covered by |"
        )?;
        writeln!(out, "| ---: | --- | --- | --- | --- | --- |")?;
        for survivor in survivors {
            let Position { line, column } = survivor.start;
            let covered_by = if survivor.covered_by_files.is_empty() {
                survivor.covered_by()
            } else {
                let files = survivor.covered_by_files.iter();
                files
                    .map(|file| code_in_cell(file))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            writeln!(
                out,
                "| {} | {:?} | {} | {} | {} → {} | {covered_by} |",
                survivor.id,
                survivor.status,
                code_in_cell(&format!("{}:{line}:{column}", survivor.file)),
                survivor.mutator,
                code_in_cell(survivor.original),
                code_in_cell(survivor.replacement),
            )?;
        }
        Ok(())
    }
}

fn code_in_cell(code: &str) -> String {
    let code = code_on_one_line(code).replace('|', "\\|");
    if code.is_empty() {
        return "_empty_".into();
    }
    let longest_run = code
        .split(|character| character != '`')
        .map(str::len)
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest_run + 1);
    let space = if longest_run > 0 { " " } else { "" };
    format!("{fence}{space}{code}{space}{fence}")
}
