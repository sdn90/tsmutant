use std::fs;
use std::path::{Path, PathBuf};

pub fn spelled_as_on_disk(path: &Path) -> PathBuf {
    match fs::canonicalize(path) {
        Ok(real) if real == path || !passes_a_symlink(path) => real,
        _ => path.into(),
    }
}

fn passes_a_symlink(path: &Path) -> bool {
    path.ancestors().any(Path::is_symlink)
}
