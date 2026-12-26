# Spikes

Each folder holds the write-up of one experiment that informed the design. The current design is in [docs/design.md](../docs/design.md). A write-up describes the state at the time of its experiment, so parts of it can differ from the current code.

The repository has only the write-ups. The experiment code and its output are not published, so a path such as `spikes/<name>/scripts` or `out/` in a write-up has no file here.

The write-ups share these terms:

| Term | Meaning |
|---|---|
| `P[m]` | The program with mutant `m` applied to the syntax tree |
| `fold` | A test that reduces the instrumented program to one mutant and compares it with `P[m]` |
| Lemma 1 | The instrumented program with mutant `m` active behaves as `P[m]`, and with no active mutant as the original program |
| Lemma 3 | If the value of a mutant never differs in the baseline run, a run with the mutant gives the same result |
| Lemma 4 | A mutant in code that runs at module load needs a new load of the module |
| Level 0, 1, 2 | How a run gets a clean state: no reload, a reload of the project modules, a new process |
| `b`, `o_x`, `r`, `o_s` | Time of one test body, overhead of one more test run, time of one reload of a test file, overhead of StrykerJS for each mutant |
| Floor | The time of the test runs that a correct verdict needs, with no overhead |
