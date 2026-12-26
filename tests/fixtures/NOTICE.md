# Third-party material in this folder

These 3 files come from other projects or are derived from them. All other files in this folder are part of tsmutant and have its [MIT licence](../../LICENSE).

| File | Source project | Licence |
|---|---|---|
| `stryker_mutants.json` | [StrykerJS](https://github.com/stryker-mutator/stryker-js) | Apache-2.0 |
| `stryker_report_src_array.json` | Output of StrykerJS 10.2.0 on [es-toolkit](https://github.com/toss/es-toolkit) | es-toolkit: MIT. StrykerJS: Apache-2.0 |
| `mutation-testing-report-schema-3.9.0.json` | [mutation-testing-elements](https://github.com/stryker-mutator/mutation-testing-elements) | Apache-2.0 |

[LICENSE-Apache-2.0.txt](LICENSE-Apache-2.0.txt) is the text of the Apache License 2.0.

## `stryker_mutants.json`

The file is derived from the unit tests of the StrykerJS mutators, in `packages/instrumenter/test/unit/mutators/` of the StrykerJS repository. Each entry has the name of a mutator, an input program, and the mutants that the StrykerJS test expects.

Changes: the cases were taken out of the TypeScript test files and written as one JSON list. Cases that the tests make in a loop are written out.

## `stryker_report_src_array.json`

The file is the JSON report of a StrykerJS 10.2.0 run on `src/array` of es-toolkit, commit `e37c4e76296699ac43204c732acedf4cd23ad1ba`. The replacement texts contain short parts of the es-toolkit source, which is Copyright (c) 2024 Viva Republica, Inc. The permission notice of es-toolkit is the same text as in [LICENSE](../../LICENSE).

Changes: only the mutator name, the replacement, the status and the location of each mutant are kept. The source text and all other fields were removed.

## `mutation-testing-report-schema-3.9.0.json`

The file is an unchanged copy of `src/mutation-testing-report-schema.json` from the npm package `mutation-testing-report-schema` 3.9.0.
