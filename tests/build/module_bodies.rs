use std::path::Path;

use serde_json::json;

use crate::node::run_node;
use crate::project::{Project, build};

#[test]
fn a_token_maps_to_its_place_in_the_typescript_file() {
    let source = "interface Shape {\n  side: number;\n}\n\n\
                  export function area(shape: Shape, unit = 'é😀'): number {\n  \
                  if (shape.side > 0 && unit !== '') return (shape as Shape).side * firstToken;\n  \
                  const label: string = '😀'; return secondToken(label);\n}\n";
    let project = Project::new(&[("src/my area.ts", source)]);
    let build = project.build();
    let module = build.module("/my area.ts");
    assert_ne!(module["baseline"], module["mutant"]);
    let source_url = format!("file://{}/src/my%20area.ts", project.root().display());
    let position = |token: &str| {
        let lines: Vec<_> = source.lines().collect();
        let line = lines.iter().position(|line| line.contains(token)).unwrap();
        let before = lines[line].split(token).next().unwrap();
        json!({
            "originalSource": source_url,
            "originalLine": line,
            "originalColumn": before.encode_utf16().count(),
        })
    };
    for kind in ["baseline", "mutant"] {
        let file = build.path.join(module[kind].as_str().unwrap());
        let tokens = ["firstToken", "secondToken"];
        let arguments = [&*file, Path::new(tokens[0]), Path::new(tokens[1])];
        let found = run_node("original_positions.mjs", &arguments);
        assert_eq!(found, json!(tokens.map(position)), "{kind}");
        let named = format!("\n//# sourceURL={source_url}\n");
        assert!(build.body(module, kind).contains(&named));
    }
}

#[test]
fn bodies_run_as_strict_modules_with_json_and_a_hashbang() {
    let project = Project::new(&[
        (
            "src/entry.ts",
            "#!/usr/bin/env node
             import data from './data.json';
             export const name: string = data.name;
             export const own = Object.keys(data).join();
             export const strict = (function () { return this === undefined; })();
             enum Size { Small = 1, Large = Small * 4 }
             export const large = Size.Large;",
        ),
        (
            "src/data.json",
            "\u{feff}{ \"__proto__\": 1, \"name\": \"it's\\n\\\"`${x}`\u{2028}\" }",
        ),
    ]);
    let build = project.build();
    let entry = build.module("/entry.ts")["id"].as_str().unwrap().to_owned();
    let values = run_node("exported_values.mjs", &[&build.path, Path::new(&entry)]);
    let expected = json!({
        "name": "it's\n\"`${x}`\u{2028}",
        "own": "__proto__,name",
        "strict": true,
        "large": 4,
    });
    assert_eq!(values, json!({ "baseline": expected, "mutant": expected }));
}

#[test]
fn a_module_without_mutants_has_one_body() {
    let project = Project::new(&[
        ("src/entry.ts", "export const yes = true;"),
        ("src/plain.ts", "export const one = 1;"),
        (
            "src/entry.test.ts",
            "import { yes } from './entry'; yes === true;",
        ),
    ]);
    let build = project.build();
    for name in ["/plain.ts", "/entry.test.ts"] {
        let module = build.module(name);
        assert_eq!(module["baseline"], module["mutant"]);
        assert!(module["mutants"].is_null());
    }
    let mutated = build.module("/entry.ts");
    assert_eq!(mutated["mutants"], json!({ "first": 1, "count": 1 }));
    assert!(
        build
            .body(mutated, "mutant")
            .contains("__tsmutant.active === 1")
    );
    assert!(
        build
            .body(mutated, "baseline")
            .contains("__tsmutant.reach(1)")
    );
}

#[test]
fn a_loop_outside_the_mutate_set_counts_steps() {
    let project = Project::new(&[
        ("src/entry.ts", "export const yes = true;"),
        (
            "src/entry.test.ts",
            "import './helper'; let n: number = 0; while (n < 3) n++;",
        ),
        (
            "src/helper.ts",
            "for (const each of [1, 2]) { String(each); }",
        ),
    ]);
    let out = project.root().join("out");
    let build = build(&project.root(), &out, &["src/entry.ts"]);
    for (name, steps) in [("/entry.test.ts", 3), ("/helper.ts", 2)] {
        let module = build.module(name);
        assert!(module["mutants"].is_null());
        assert_eq!(module["baseline"], module["mutant"]);
        let id = Path::new(module["id"].as_str().unwrap());
        let counted = run_node("module_steps.mjs", &[&build.path, id]);
        assert_eq!(counted, json!({ "baseline": steps, "mutant": steps }));
    }
}
