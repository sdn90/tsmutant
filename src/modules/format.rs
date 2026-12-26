use std::path::Path;

use oxc::span::SourceType;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleFormat {
    Script(SourceType),
    Json,
}

impl ModuleFormat {
    pub fn of(path: &Path) -> Option<Self> {
        if path.extension()? == "json" {
            return Some(Self::Json);
        }
        SourceType::from_path(path)
            .ok()
            .filter(|source_type| !source_type.is_typescript_definition())
            .map(|source_type| Self::Script(source_type.with_module(true)))
    }
}
