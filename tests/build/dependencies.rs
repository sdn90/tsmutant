use serde_json::json;

use crate::project::Project;

#[test]
fn each_kind_of_import_gets_its_target_in_source_order() {
    let project = Project::new(&[
        (
            "tsconfig.json",
            r#"{ "compilerOptions": { "paths": { "@lib/*": ["./src/lib/*"] } } }"#,
        ),
        (
            "src/entry.ts",
            "import { sum } from '@lib/sum';
             export const lazy = () => import('./lib/lazy.js');
             import './style.css';
             import type { Shape } from './shape';
             import raw from './lib/sum.ts?raw';
             import { readFileSync } from 'fs';
             import data from './data.json';
             import { helper } from 'helper';
             import { gone } from './gone';
             export * from './lib/late';
             export const again = () => import('@lib/sum');
             export const shape: Shape = sum(raw, readFileSync, data, helper, gone);",
        ),
        ("src/shape.ts", "export type Shape = number;"),
        ("src/style.css", "a {}"),
        ("src/data.json", "{}"),
        (
            "src/lib/sum.ts",
            "export const sum = (...all) => all.length;",
        ),
        ("src/lib/lazy.ts", "export const lazy = 1;"),
        ("src/lib/late.ts", "export const late = 1;"),
        (
            "node_modules/helper/package.json",
            r#"{ "exports": { "browser": "./browser.js", "module": "./bundler.js", "import": "./node.js" } }"#,
        ),
        ("node_modules/helper/node.js", ""),
        ("node_modules/helper/browser.js", ""),
        ("node_modules/helper/bundler.js", ""),
    ]);
    let build = project.build();
    let root = project.root();
    let inside = |path: &str| root.join(path).to_str().unwrap().to_owned();
    let dependencies = &build.module("/entry.ts")["dependencies"];
    let supported: Vec<_> = dependencies
        .as_array()
        .unwrap()
        .iter()
        .filter(|dependency| dependency["unsupported"].is_null())
        .cloned()
        .collect();
    assert_eq!(
        supported,
        [
            json!({ "specifier": "@lib/sum", "module": inside("src/lib/sum.ts") }),
            json!({ "specifier": "./lib/lazy.js", "module": inside("src/lib/lazy.ts") }),
            json!({ "specifier": "fs", "builtin": "node:fs" }),
            json!({ "specifier": "./data.json", "module": inside("src/data.json") }),
            json!({ "specifier": "helper", "external": inside("node_modules/helper/node.js") }),
            json!({ "specifier": "./lib/late", "module": inside("src/lib/late.ts") }),
        ]
    );
    for (index, specifier, reason) in [
        (2, "./style.css", "is not a JavaScript"),
        (3, "./lib/sum.ts?raw", "?raw"),
        (7, "./gone", "Cannot find"),
    ] {
        assert_eq!(dependencies[index]["specifier"], specifier);
        let recorded = dependencies[index]["unsupported"].as_str().unwrap();
        assert!(recorded.contains(reason), "{specifier}: {recorded}");
    }
}

#[test]
fn unused_imports_stay_only_with_verbatim_module_syntax() {
    let entry = "import { Shape } from './shape'; export const area = (shape: Shape) => 1;";
    for (verbatim, expected) in [(true, 1), (false, 0)] {
        let tsconfig =
            json!({ "compilerOptions": { "verbatimModuleSyntax": verbatim } }).to_string();
        let project = Project::new(&[
            ("tsconfig.json", &tsconfig),
            ("src/entry.ts", entry),
            ("src/shape.ts", "export type Shape = number;"),
        ]);
        let build = project.build();
        let dependencies = &build.module("/entry.ts")["dependencies"];
        assert_eq!(dependencies.as_array().unwrap().len(), expected);
    }
}
