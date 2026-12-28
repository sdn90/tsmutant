use std::fs;

use tempfile::TempDir;

use crate::modules::discovery::{AutoSourceInputs, SourceFiles, find_auto_source_files};
use crate::modules::graph::load_graph_with_aliases;
use crate::modules::manifest::{Dependency, DependencyTarget, ModuleId};
use crate::modules::project::ProjectRoot;
use crate::modules::resolve::ModuleAlias;

struct AliasedProject {
    _directory: TempDir,
    root: ProjectRoot,
}

impl AliasedProject {
    fn with(files: &[(&str, &str)]) -> Self {
        let directory = TempDir::new().unwrap();
        for (name, text) in files {
            let path = directory.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let root = ProjectRoot::open(directory.path()).unwrap();
        Self {
            _directory: directory,
            root,
        }
    }

    fn module(&self, name: &str) -> ModuleId {
        ModuleId::from_path(&self.root.path().join(name)).unwrap()
    }

    fn aliases(&self, aliases: &[(&str, &str)]) -> Vec<ModuleAlias> {
        aliases
            .iter()
            .map(|(find, replacement)| ModuleAlias {
                find: (*find).into(),
                replacement: format!("{}/{replacement}", self.root.path().display()),
            })
            .collect()
    }

    fn dependencies(&self, importer: &str, aliases: &[(&str, &str)]) -> Vec<Dependency> {
        let importer = self.module(importer);
        let files = SourceFiles {
            tests: [importer.clone()].into(),
            ..SourceFiles::default()
        };
        let graph = load_graph_with_aliases(&self.root, &files, &self.aliases(aliases)).unwrap();
        graph[&importer].dependencies().into()
    }

    fn dependency(&self, specifier: &str, module: &str) -> Dependency {
        Dependency {
            specifier: specifier.into(),
            target: DependencyTarget::Module(self.module(module)),
        }
    }
}

#[test]
fn an_alias_matches_whole_segments_and_the_dependency_keeps_the_specifier_of_the_source() {
    let project = AliasedProject::with(&[
        (
            "a.spec.ts",
            "import '@'; import '@/foo'; import '@scope/pkg';",
        ),
        ("src/index.ts", "export {};"),
        ("src/foo.ts", "export {};"),
        ("srcscope/pkg.ts", "export {};"),
        ("node_modules/@scope/pkg/index.js", "export {};"),
    ]);
    let package = project.root.path().join("node_modules/@scope/pkg/index.js");
    assert_eq!(
        project.dependencies("a.spec.ts", &[("@", "src")]),
        [
            project.dependency("@", "src/index.ts"),
            project.dependency("@/foo", "src/foo.ts"),
            Dependency {
                specifier: "@scope/pkg".into(),
                target: DependencyTarget::External(package),
            },
        ]
    );
}

#[test]
fn an_alias_that_ends_with_a_slash_matches_prefix_only_when_replacement_ends_with_a_slash() {
    let project = AliasedProject::with(&[
        ("a.spec.ts", "import '@/foo';"),
        ("src/foo.ts", "export {};"),
    ]);
    assert_eq!(
        project.dependencies("a.spec.ts", &[("@/", "src/")]),
        [project.dependency("@/foo", "src/foo.ts")]
    );

    let mismatched = AliasedProject::with(&[
        ("a.spec.ts", "import '@/oo';"),
        ("src/foo.ts", "export {};"),
    ]);
    let deps = mismatched.dependencies("a.spec.ts", &[("@/", "src/f")]);
    assert!(matches!(
        deps.as_slice(),
        [Dependency {
            specifier,
            target: DependencyTarget::Unsupported(_),
        }] if specifier == "@/oo"
    ));
}

#[test]
fn a_root_relative_alias_resolves_against_the_project_root() {
    let project = AliasedProject::with(&[
        ("a.spec.ts", "import '@/foo';"),
        ("src/foo.ts", "export {};"),
    ]);
    let importer = project.module("a.spec.ts");
    let files = SourceFiles {
        tests: [importer.clone()].into(),
        ..SourceFiles::default()
    };
    let aliases = [ModuleAlias {
        find: "@".into(),
        replacement: "/src".into(),
    }];
    let graph = load_graph_with_aliases(&project.root, &files, &aliases).unwrap();
    assert_eq!(
        graph[&importer].dependencies(),
        [project.dependency("@/foo", "src/foo.ts")]
    );
}

#[test]
fn the_first_alias_that_matches_wins() {
    let project = AliasedProject::with(&[
        ("a.spec.ts", "import '@/lib/foo';"),
        ("src/lib/foo.ts", "export {};"),
        ("other/foo.ts", "export {};"),
    ]);
    let general = ("@", "src");
    let specific = ("@/lib", "other");
    assert_eq!(
        project.dependencies("a.spec.ts", &[general, specific]),
        [project.dependency("@/lib/foo", "src/lib/foo.ts")]
    );
    assert_eq!(
        project.dependencies("a.spec.ts", &[specific, general]),
        [project.dependency("@/lib/foo", "other/foo.ts")]
    );
}

#[test]
fn auto_discovery_follows_an_aliased_import() {
    let project = AliasedProject::with(&[
        ("a.spec.ts", "import '@/math';"),
        ("lib/math.ts", "export const one = 1;"),
    ]);
    let test_file = project.root.path().join("a.spec.ts");
    let found = find_auto_source_files(
        &project.root,
        AutoSourceInputs {
            test_files: &[test_file],
            aliases: &project.aliases(&[("@", "lib")]),
            ..AutoSourceInputs::default()
        },
    )
    .unwrap();
    assert_eq!(
        found.mutated.into_keys().collect::<Vec<_>>(),
        [project.module("lib/math.ts")]
    );
}
