use std::fs;

use crate::project::{Project, succeeded};

fn differences(files: &[(&str, &str)]) -> Option<String> {
    let project = Project::with_files(files)?;
    let run = project.run_report(&[]);
    let (mut command, oracle) = project.oracle_command(&["--all"]);
    succeeded(&command.output().unwrap());
    let comparison = project.compare(&run, &oracle, &[]);
    for file in [run, oracle] {
        fs::remove_file(file).unwrap();
    }
    Some(comparison)
}

fn assert_no_difference(files: &[(&str, &str)]) {
    if let Some(comparison) = differences(files) {
        assert!(!comparison.contains("DIFFERENCE"), "{comparison}");
    }
}

const PACKAGE: (&str, &str) = ("package.json", r#"{ "name": "fixture", "type": "module" }"#);

#[test]
fn a_test_that_needs_an_earlier_test_gives_no_false_kill() {
    assert_no_difference(&[
        PACKAGE,
        (
            "src/label.ts",
            "export const label = (count: number) => count + 'px';",
        ),
        (
            "src/label.spec.ts",
            "import { expect, it } from 'vitest';
            import { label } from './label';
            let count = 0;
            it('prepares the count', () => { count = 1; });
            it('uses the prepared count', () => {
                expect(count).toBe(1);
                expect(label(count)).toBeTypeOf('string');
            });",
        ),
    ]);
}

#[test]
fn a_test_file_with_an_unsupported_environment_gives_no_false_survivor() {
    assert_no_difference(&[
        PACKAGE,
        ("src/size.ts", "export const size = () => 1;"),
        (
            "src/size.spec.ts",
            "// @vitest-environment happy-dom
            import { expect, it } from 'vitest';
            import { size } from './size';
            it('has a size', () => expect(size()).toBe(1));",
        ),
    ]);
}

#[test]
fn a_test_that_reads_function_text_gives_no_false_survivor() {
    assert_no_difference(&[
        PACKAGE,
        ("src/size.ts", "export const size = () => 1;"),
        (
            "src/size.spec.ts",
            "import { expect, it } from 'vitest';
            import { size } from './size';
            it('has a size', () => expect(size()).toBe(1));
            it('reads function text', () => {
                function branch(positive: boolean) {
                    if (positive) {
                        return 1;
                    }
                    return -1;
                }
                expect(branch.toString()).toContain('};');
            });",
        ),
    ]);
}
