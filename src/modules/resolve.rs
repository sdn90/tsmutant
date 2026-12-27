use std::borrow::Cow;
use std::path::Path;

use oxc_resolver::{ResolveError, ResolveOptions, Resolver, TsconfigDiscovery};
use serde::{Deserialize, Serialize};

use crate::modules::discovery::SourceFiles;
use crate::modules::format::ModuleFormat;
use crate::modules::javascript::UnusedImports;
use crate::modules::manifest::{DependencyTarget, ModuleId};
use crate::modules::project::{ProjectRoot, is_installed};
use crate::modules::spelling::spelled_as_on_disk;

const NATIVE_EXTENSIONS: [&str; 2] = ["node", "wasm"];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleAlias {
    pub find: String,
    pub replacement: String,
}

impl ModuleAlias {
    fn rewrite(&self, specifier: &str) -> Option<String> {
        let rest = specifier.strip_prefix(&self.find)?;
        let is_match = (self.find.ends_with('/') && self.replacement.ends_with('/'))
            || rest.is_empty()
            || rest.starts_with('/');
        is_match.then(|| format!("{}{rest}", self.replacement))
    }
}

pub struct ModuleResolver<'p> {
    root: &'p ProjectRoot,
    files: &'p SourceFiles,
    aliases: &'p [ModuleAlias],
    resolver: Resolver,
}

impl<'p> ModuleResolver<'p> {
    pub fn new(root: &'p ProjectRoot, files: &'p SourceFiles) -> Self {
        Self::with_aliases(root, files, &[])
    }

    pub fn with_aliases(
        root: &'p ProjectRoot,
        files: &'p SourceFiles,
        aliases: &'p [ModuleAlias],
    ) -> Self {
        Self {
            root,
            files,
            aliases,
            resolver: Resolver::new(vitest_resolve_options(root)),
        }
    }

    pub fn unused_imports(&self, module: &ModuleId) -> Result<UnusedImports, ResolveError> {
        let tsconfig = self.resolver.find_tsconfig(module.path())?;
        let verbatim =
            tsconfig.and_then(|tsconfig| tsconfig.compiler_options.verbatim_module_syntax);
        Ok(if verbatim == Some(true) {
            UnusedImports::Keep
        } else {
            UnusedImports::Remove
        })
    }

    pub fn resolve(&self, importer: &ModuleId, specifier: &str) -> DependencyTarget {
        let aliased = self
            .aliases
            .iter()
            .find_map(|alias| alias.rewrite(specifier));
        let specifier = aliased.as_deref().unwrap_or(specifier);
        match self.resolver.resolve_file(importer.path(), specifier) {
            Ok(resolution) => match resolution.query() {
                Some(query) => DependencyTarget::Unsupported(format!(
                    "the import query `{query}` needs a Vite plugin"
                )),
                None => self.classify(&self.file_on_disk(resolution.path())),
            },
            Err(ResolveError::Builtin { resolved, .. }) => DependencyTarget::Builtin(resolved),
            Err(error) => DependencyTarget::Unsupported(error.to_string()),
        }
    }

    fn file_on_disk<'f>(&self, file: &'f Path) -> Cow<'f, Path> {
        if is_installed(file) || self.files.has(file) {
            file.into()
        } else {
            spelled_as_on_disk(file).into()
        }
    }

    fn classify(&self, file: &Path) -> DependencyTarget {
        let unsupported =
            |reason: &str| DependencyTarget::Unsupported(format!("{} {reason}", file.display()));
        let Some(id) = ModuleId::from_path(file) else {
            return unsupported("is not a UTF-8 path");
        };
        let is_script = ModuleFormat::of(file).is_some();
        if self.root.owns(file) {
            return if is_script {
                DependencyTarget::Module(id)
            } else {
                unsupported("is not a JavaScript, TypeScript or JSON file")
            };
        }
        let runs_in_node = is_script
            || file.extension().is_none_or(|extension| {
                NATIVE_EXTENSIONS.iter().any(|native| extension == *native)
            });
        if runs_in_node {
            DependencyTarget::External(file.into())
        } else {
            unsupported("is not a file that Node can import")
        }
    }
}

fn vitest_resolve_options(root: &ProjectRoot) -> ResolveOptions {
    let strings = |texts: &[&str]| texts.iter().map(|&text| text.into()).collect::<Vec<_>>();
    ResolveOptions {
        roots: vec![root.path().to_owned()],
        tsconfig: Some(TsconfigDiscovery::Auto),
        extensions: strings(&[".mjs", ".js", ".mts", ".ts", ".jsx", ".tsx", ".json"]),
        extension_alias: vec![
            (".js".into(), strings(&[".js", ".ts", ".tsx"])),
            (".mjs".into(), strings(&[".mjs", ".mts"])),
            (".cjs".into(), strings(&[".cjs", ".cts"])),
            (".jsx".into(), strings(&[".jsx", ".tsx"])),
        ],
        condition_names: strings(&["node", "import", "development", "default"]),
        main_fields: strings(&["main"]),
        builtin_modules: true,
        ..ResolveOptions::default()
    }
}
