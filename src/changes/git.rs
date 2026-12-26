use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::changes::error::ChangesError;
use crate::changes::lines::ChangedFiles;

pub fn changed_files(project: &Path, revision: &str) -> Result<ChangedFiles, ChangesError> {
    let location = git(project, &["rev-parse", "--show-toplevel", "--show-prefix"])?;
    let Some((repository, pathspec)) = parse_location(&location) else {
        return Err(ChangesError::NoRepository(project.into()));
    };
    let output_of = |arguments: &[&str]| -> Result<Vec<u8>, ChangesError> {
        let output = git(&repository, arguments)?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(ChangesError::Git {
                revision: revision.into(),
                errors: String::from_utf8_lossy(&output.stderr).trim().into(),
            })
        }
    };
    let commit = format!("{revision}^{{commit}}");
    let resolved = git(
        project,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &commit,
        ],
    )?;
    if !resolved.status.success() {
        return Err(ChangesError::UnknownRevision(revision.into()));
    }
    let commit = String::from_utf8_lossy(&resolved.stdout);
    let patch = output_of(&[
        "diff",
        "--unified=0",
        "--inter-hunk-context=0",
        "--no-relative",
        "--no-prefix",
        "--no-renames",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--text",
        "--ignore-submodules",
        "--submodule=short",
        commit.trim(),
        "--",
        &pathspec,
    ])?;
    let new_files = output_of(&[
        "ls-files",
        "--others",
        "--exclude-standard",
        "-z",
        "--",
        &pathspec,
    ])?;
    ChangedFiles::parse(&repository, &patch, &new_files)
}

fn parse_location(location: &Output) -> Option<(PathBuf, String)> {
    if !location.status.success() {
        return None;
    }
    let (repository, project) = str::from_utf8(&location.stdout).ok()?.split_once('\n')?;
    let project = project.strip_suffix('\n')?;
    Some((repository.into(), format!(":(top,icase,literal){project}")))
}

fn git(directory: &Path, arguments: &[&str]) -> Result<Output, ChangesError> {
    Command::new("git")
        .args(arguments)
        .current_dir(directory)
        .output()
        .map_err(ChangesError::Launch)
}
