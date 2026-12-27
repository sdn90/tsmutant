use std::fmt::{self, Display, Formatter};
use std::path::{Path, PathBuf};

use crate::report::position::Position;
use crate::report::survivors::{SurvivorReport, code_on_one_line};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnnotationLevel {
    Warning,
    Error,
}

pub struct GithubAnnotations<'s> {
    pub report: &'s SurvivorReport<'s>,
    pub level: AnnotationLevel,
    pub project_in_repository: PathBuf,
}

impl Display for GithubAnnotations<'_> {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        let level = match self.level {
            AnnotationLevel::Warning => "warning",
            AnnotationLevel::Error => "error",
        };
        for survivor in &self.report.survivors {
            let Position { line, column } = survivor.start;
            let status = survivor.status;
            let file = self.project_in_repository.join(survivor.file);
            let title = format!("{status:?}: {} ({})", survivor.mutator, survivor.id);
            let message = format!(
                "Mutant {status:?}: `{}` -> `{}` (covered by: {})",
                code_on_one_line(survivor.original),
                code_on_one_line(survivor.replacement),
                survivor.covered_by()
            );
            writeln!(
                out,
                "::{level} file={},line={line},col={column},title={}::{}",
                escaped_property(&file.to_string_lossy()),
                escaped_property(&title),
                escaped_message(&message)
            )?;
        }
        writeln!(out, "{}", self.report.counts)
    }
}

pub fn path_in_repository(project: &Path) -> PathBuf {
    project
        .ancestors()
        .find(|directory| directory.join(".git").exists())
        .and_then(|repository| project.strip_prefix(repository).ok())
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn escaped_message(text: &str) -> String {
    text.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

fn escaped_property(text: &str) -> String {
    escaped_message(text)
        .replace(':', "%3A")
        .replace(',', "%2C")
}
