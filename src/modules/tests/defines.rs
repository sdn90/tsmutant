use std::fs;

use globset::Glob;
use oxc::transformer_plugins::ReplaceGlobalDefinesConfig;
use tempfile::TempDir;

use crate::modules::build::{BuildOptions, build_project_with_options};
use crate::modules::discovery::find_source_files;
use crate::modules::project::ProjectRoot;

struct Built {
    mutated_texts: Vec<String>,
    baseline: String,
    mutant: String,
}

fn build(text: &str, defines: &[(&str, &str)]) -> Built {
    let project = TempDir::new().unwrap();
    let output = TempDir::new().unwrap();
    fs::write(project.path().join("a.ts"), text).unwrap();
    let root = ProjectRoot::open(project.path()).unwrap();
    let files = find_source_files(&root, &[Glob::new("**").unwrap()], None).unwrap();
    let config = (!defines.is_empty()).then(|| ReplaceGlobalDefinesConfig::new(defines).unwrap());
    let directory = output.path().join("build");
    let options = BuildOptions {
        defines: config.as_ref(),
        ..BuildOptions::default()
    };
    let manifest = build_project_with_options(&root, &files, &directory, &options)
        .unwrap()
        .manifest;
    let body = |path: &str| {
        let body = fs::read_to_string(directory.join(path)).unwrap();
        body.split("//# sourceURL").next().unwrap().to_owned()
    };
    let [module] = manifest.modules.as_slice() else {
        panic!("one module")
    };
    Built {
        mutated_texts: manifest
            .mutants
            .iter()
            .map(|mutant| text[mutant.start_byte as usize..mutant.end_byte as usize].to_owned())
            .collect(),
        baseline: body(&module.baseline),
        mutant: body(&module.mutant),
    }
}

#[test]
fn defines_are_replaced_in_both_builds_and_are_never_mutated() {
    let text = "export const sum = (n: number) => n + __EXPR__ * MY_OBJ.VAL;";
    let defines = [("__EXPR__", "true ? 11 + 22 : 0"), ("MY_OBJ.VAL", "42")];
    let without = build(text, &[]);
    let with = build(text, &defines);

    assert!(!without.mutated_texts.is_empty());
    assert_eq!(with.mutated_texts, without.mutated_texts);
    for body in [&with.baseline, &with.mutant] {
        assert!(body.contains("true ? 11 + 22 : 0"), "{body}");
        assert!(body.contains("42"), "{body}");
        assert!(
            !body.contains("__EXPR__") && !body.contains("MY_OBJ"),
            "{body}"
        );
    }
    assert!(without.baseline.contains("__EXPR__") && without.baseline.contains("MY_OBJ.VAL"));
}

#[test]
fn a_local_binding_shadows_a_define() {
    let text = "export const read = (MY_OBJ: { VAL: number }) => MY_OBJ.VAL;";
    let Built { baseline, .. } = build(text, &[("MY_OBJ.VAL", "42")]);
    assert!(baseline.contains("MY_OBJ.VAL") && !baseline.contains("42"));
}
