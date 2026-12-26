use crate::project::Project;

#[test]
fn a_failing_baseline_stops_the_oracle_and_names_the_failed_test() {
    let Some(project) = Project::new() else {
        return;
    };
    project.write(
        "src/broken.spec.ts",
        "import { expect, test } from 'vitest';
        import { count } from './count';
        test('is broken', () => expect(count(1)).toBe(2));",
    );
    let mutant = project.mutant("src/count.ts", "index++", "index--");
    let error = project.oracle_error(&["--mutants", &mutant]);
    assert!(error.contains("the baseline does not pass"), "{error}");
    assert!(error.contains("src/broken.spec.ts"), "{error}");
    assert!(error.contains("failed tests: is broken"), "{error}");
}

#[test]
fn a_test_file_that_no_mutant_reaches_is_not_part_of_the_baseline() {
    let Some(project) = Project::new() else {
        return;
    };
    project.write(
        "src/broken.spec.ts",
        "import { expect, test } from 'vitest'; test('is broken', () => expect(1).toBe(2));",
    );
    let mutant = project.mutant("src/table.ts", "[1, 2]", "[]");
    project.report(&["--mutants", &mutant]);
}
