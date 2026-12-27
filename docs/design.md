# Design

This document explains how tsmutant works and why it has this shape. It is for an engineer who wants to change the code or to judge the verdicts. For use and options, see the [README](../README.md). For measurements, see [benchmarks/README.md](../benchmarks/README.md). The write-ups in [spikes/](../spikes/README.md) hold the experiments behind the main choices.

## The problem

A mutation tester changes the source in one place, runs the tests, and records whether a test fails. A real project has thousands of such changes. es-toolkit has 12,730 mutants, so any cost that repeats for each mutant decides the total time.

Most of that repeated cost is not test code. On `src/array` of es-toolkit, StrykerJS spends a median of 64 ms for each normal mutant, because each pair of a mutant and a test file gets a new worker thread, a new import and a new collection. The processor time that the tests themselves need is about 25 µs for each pair. The other large cost is waiting. In that folder, 3 source files with runaway mutants cause 83 % of the StrykerJS mutation phase, and about 97 % of the time in the test bodies is sleep on timers.

The goal is to pay only for the tests that a correct verdict needs. A verdict must also agree with stock vitest on the plain mutated source. Speed that changes a verdict has no value, so each shortcut in this document has a condition that makes it safe, and a fallback when the condition does not hold.

## The model

### One program with all mutants

tsmutant puts all mutants into one instrumented program and selects one of them at run time. This technique has the name mutant schemata. A mutated expression becomes a ternary on a number:

```js
__tsmutant.active === 7 ? a - b : a + b
```

The value 0 means that no mutant is active. The program is built one time, and a change of the mutant is a change of one field.

The rewrite works on the syntax tree and not on the text. A replaced operator token can give another tree: `a || b || c` with the second `||` changed to `&&` in the text is `a || (b && c)`, not `(a || b) && c`. The ternary fits each position that holds a value. Positions that hold a reference, such as the operand of `delete` or the callee in `a.b()`, get the switch on the full surrounding expression. Statement mutants use other forms, for example an early return for a removed function body. Some positions never hold a switch, because any switch there changes the meaning of the program. Examples are directives, module specifiers, types and enum members.

There are 2 builds of each module, made from one table of mutation sites:

- The **baseline build** has record helpers in place of the ternaries. It records which mutants a test reaches, and whether the value of the mutant is different from the original value.
- The **mutant build** has the ternaries.

Both builds also count loop steps. The tests of the mutator fold the mutant build back for each mutant, and compare the result with an independent text mutant.

### Reach and the baseline

Before any mutant runs, tsmutant runs each test file 2 times with the baseline build. This gives the reach of each test: the set of mutants whose code the test evaluates. Code that runs during load, collection, `beforeAll` or `afterAll` belongs to the whole file, not to one test.

If no run of a file evaluates a mutant, the file cannot detect it. The same is true if the mutant is evaluated but its value never differs, as long as the replaced expression has no side effects. tsmutant uses this second filter only for numbers, strings and booleans. All other values count as different.

These filters need a baseline that repeats. If the 2 runs differ in reach or in step counts, the file has no reach data. It is then needed for each mutant in its import closure. This is slower, but it cannot lose a detection. A test that fails in both runs is a known failure. Its file stays in use and only the results of that test are ignored. A file that fails in only 1 of the 2 runs is excluded, because the same failure in a mutant run would look like a detection.

### The unit of evidence

The evidence for a verdict is a set of runs. One run is `(mutant, test file, selection)`. The mutant is active before the file loads, so mutants in top-level code need no special case. The project modules load again for each run, the file is collected again, and the selected tests run in file order with the concurrency that the file asks for. The run stops at the first failure.

There are 2 selections:

- **Covering**: the tests of the file that reach the mutant.
- **Whole**: all tests of the file.

The covering tests run first, because they are few and usually find the mutant. If they pass, the whole file runs too. A test that does not reach the mutant can still see state that another test left behind, so a passing selection does not prove that the file passes.

A selection can also fail for a reason that is not the mutant, for example because its tests depend on a test outside the selection. The first time a selection detects a mutant, tsmutant runs the same selection with no mutant. If that run fails, the selection gives no evidence and the whole file decides.

### Verdicts

The verdict is a pure function of the stored evidence. It lives in `src/verdict.rs` and does not know how a run was made.

| Verdict | Condition | Claim |
|---|---|---|
| `Killed` | One run fails | Stock vitest fails a test file with this mutant, or the covering tests of a file fail when they run alone in file order |
| `Timeout` | No run fails, and one run goes over a limit or makes no progress | The same claim as `Killed` |
| `Survived` | All required runs pass, or no value ever differs | Stock vitest passes each test file with this mutant |
| `NoCoverage` | No test reaches the mutant | The same claim as `Survived` |
| `Ignored` | The result would be `Survived` or `NoCoverage`, but an incomplete test file can reach the mutant | None |

A test file is incomplete if it is excluded or if it has a known failure. `Ignored` replaces only the 2 verdicts that claim that nothing detects the mutant. A detection by another file stays valid.

One detection is enough for `Killed` or `Timeout`, so the work on a mutant stops there. `Survived` needs each required run. There is no safe way to skip one, because a failure in any of them changes the verdict.

The runs of one mutant go in a fixed order, one after the other on one worker. The report therefore does not depend on which worker is faster.

## The 2 run loops

A run loop is the part that loads modules, runs setup, runs the tests and resets the state. tsmutant has 2 of them, because no single one is both fast and complete.

The **fast run loop** is a part of tsmutant. It loads modules from memory with its own loader, and uses the `@vitest/*` packages of the project for the test API. A new instance of the project modules costs a median of 30 µs for a test file of es-toolkit. After each run the worker compares global values with their first state. If a run left something that a reload does not repair, the process is replaced.

The **stock run loop** drives the project's own vitest through its Node API. A Vite plugin gives the instrumented source to the project's pipeline, so aliases, plugins, `vi.mock`, setup files and DOM environments work as they do without tsmutant. A check confirms that each project module went through the plugin. Without it, a module that Vite bundled earlier would run with no mutants and no error.

Stock vitest starts a new worker for each run, and that start is about two thirds of the cost of a small run. tsmutant wraps the pool of the project and keeps the worker process. Vitest still receives the normal start, run and stop messages, and it makes and removes the DOM page itself. Between 2 runs, tsmutant restores globals, prototypes and environment variables, stops timers and loads packages again. A worker is replaced after 250 runs, because its memory grows.

| Test file | New worker for each run | Kept worker |
|---|---|---|
| es-toolkit `chunk.spec.ts`, 2 modules, `forks` | 73.5 ms | 2.9 ms |
| es-toolkit `template.spec.ts`, 414 modules, `forks` | 123.7 ms | 13.1 ms |
| OpenHands `back-nav-button.test.tsx`, 52 modules, jsdom | 538 ms | 83.9 ms |
| OpenHands `root-layout.test.tsx`, 289 modules, jsdom | 1,231 ms | 353 ms |

The values are medians with 1 lane. The 2 es-toolkit rows were measured before the renewal of DOM state was added, which costs a Node test file 1 to 2 ms more.

The wrapper uses private messages of vitest 4. For this reason a start check compares its behavior with what is expected before any result counts. If the check fails, or if the pool is not one that can be renewed, the stock pool runs with a new worker for each run. The Cloudflare Workers pool always gets a new `workerd` process, because a kept one leaked D1 and Durable Object data into the next run.

### How a test file is routed

With `--run-loop auto`, a test file runs in the fast loop unless there is a reason that it cannot. There are 3 points where a file can go to the stock loop:

1. The vitest config has a setting that the fast loop does not apply, such as `globalSetup`, a Vite plugin, or a setup file that is not a script of the project. All files go to stock vitest, and no fast worker starts.
2. The test file, a setup file or one of their static imports needs a feature that the fast loop lacks, such as `vi.mock` or a DOM environment.
3. The fast baseline refuses the file, or one of its tests fails there with no mutant.

The route is a property of the file, not of the mutant. A mutant that files of both loops reach gets evidence from both, and the verdict function joins it. The report records the loop of each file and the reason in `config.testFileLoops`.

### The order of runs

For one mutant, fast files run before stock files, because a fast run costs less and a detection ends the work. Fast files are ordered by their baseline timers, then by the number of mutants that they reach, then by their steps.

Stock runs are expensive, so the order matters more there. The file that is most about the mutated source runs first. The rank uses the words that the 2 file names share, and then the share of the mutants reached by the test file that are in this source file. On a sample of 455 killed mutants of OpenHands, this order needed 628 runs, compared to 5,741 with the earlier order. The floor is 455.

Both loops share the lanes of `--jobs`. A sleeping test does not use a processor core, so up to 2 more lanes for each job take the mutants whose tests mostly wait.

## Limits on a run

A mutant can make a loop endless. A wall-clock timeout finds this slowly and depends on the load of the machine. tsmutant uses counts instead, and takes the budget of each run from the baseline of the same tests.

| Limit | Budget | Purpose |
|---|---|---|
| Steps | 10 times the baseline steps, plus 20,000 | Stops an endless loop in project code |
| Timers | 5 times the baseline timers, plus 20 | Stops code that starts timers without end. Fast loop only |
| Wall clock | 5 times the baseline time, plus 2 s | Stops a loop that no counter sees, for example inside a package |

Each loop iteration in project code counts as a step, and so does each read of the switch. When the counter passes its budget it throws. User code can catch that error, so the harness also records that the budget was passed. A test cannot pass after that. In the stock loop, the worker writes a signal to its error output, so the lane knows the reason even if it must stop the worker.

The step and timer budgets do not depend on the machine load. They are still a convention: a mutant that is correct but much slower than the original counts as `Timeout`.

## The virtual clock

In the fast loop, time moves forward when nothing else can happen. If timers are the only pending work, the clock moves to the earliest one, and a test that sleeps for 500 ms takes no real time. All timers that are due at that moment fire in the order that Node gives them.

If a file, a socket, a child process, a thread or another native operation is pending, the clock does not move, and the timer fires at its real time. If nothing at all is pending, the run cannot continue. It ends with no progress and counts as a detection.

The clock is in place before vitest loads. Test deadlines, `vi.waitFor`, `expect.poll` and fake timers therefore all use the same time. `Date`, `performance.now` and `process.hrtime` follow it too. Some clock reads stay real, such as `Event.timeStamp` and the clocks in child processes.

The virtual clock has 2 visible effects:

- A loop that reads the clock until a time is reached uses real time. In es-toolkit, 2 test files do this and use about half of the processor time of a full run.
- A skipped wait is never late. In Node a timer is usually 1 to 2 ms late. A mutant that stock vitest detects only through that delay survives here. The known example is `debounce.ts:205` in es-toolkit, which stock vitest itself fails in about 6 of 10 runs.

The stock loop has the real clock, because a virtual clock must load before vitest and the pool belongs to the project.

## Failures that depend on time

A busy machine can make a correct test fail. Such a failure must not become a kill.

During the baseline, tsmutant notes each test that reads a clock or starts a timer. In the stock loop it also notes a test that starts a child process or listens on a socket. These tests are time-sensitive. When a time-sensitive test fails with a mutant active, the same run starts one more time, and the second result is the result. A stop at the wall-clock limit gets a second run in every file. A failure that is not tied to a measured test gets one if any part of the file is time-sensitive.

All other failures count at once. The step and timer budgets also need no second run.

In one run on the OpenHands subset, 1,009 failures ran a second time and 9 did not repeat. The rule does not remove all false kills. A test that fails 2 times in a row by chance is still reported as `Killed`.

## The result cache

The cache holds evidence, not verdicts. One record belongs to one test file. It holds the baseline of the file and the outcome of each run. A stored outcome goes through the same scheduler and the same verdict function as a new one, so a cached run gives the same report.

The key of a record is a BLAKE3 hash of everything that can change the outcome:

- the tsmutant executable, the run loop and the resolved settings
- the Node version, the platform, the locale and the time zone
- the environment variables, without those that a terminal sets for each session
- each `package.json`, lockfile and install state file that the project or an imported package can see
- the test file, its snapshot file, and the path, source text and resolved imports of each module in its import closure
- all project files, if the closure imports a package other than vitest, or if the file runs in the stock loop

A mutant has a number inside its closure, not a global number. A change in a file outside the closure therefore keeps the record.

If tsmutant cannot name every input, it stores nothing. This applies to a file that imports `fs` or another module that reaches outside the process, an import with a computed specifier, a project with no lockfile, and a stock project with setup files. Results that can depend on the machine load are never stored either. These are baselines that do not repeat or that fail, stops at the wall clock, and time-sensitive failures.

Each test file keeps its 8 newest records. A run that stops before its end stores nothing.

`--diff` is a separate filter. It keeps the mutants whose lines differ from a git revision. The build still holds all mutants, so a partial run and a full run share records.

## The oracle and `compare`

The claims in the verdict table can be tested, and tsmutant has 2 commands for this.

`tsmutant oracle` is the ground truth. It copies the project, writes one mutant as plain source text, and starts stock vitest in a new process on all test files that can import the mutated module. It uses no instrumentation, no kept worker and no virtual clock. It is slow: the median was 5.2 s for each mutant on es-toolkit.

`tsmutant compare` checks a run report against oracle reports. For `Survived` and `NoCoverage`, all files must pass. For `Killed` and `Timeout`, a file must fail. If all files pass, `compare` asks the oracle to run only the covering tests of the test file that made the detection. They must fail with the mutant and pass without it. `Ignored` makes no claim, so there is nothing to check.

| Project | Mutants that the oracle ran | Differences |
|---|---|---|
| es-toolkit, all of `src` | 2,747 | 1 |
| OpenHands, 10 source files | 1,166 | 0 |
| A Cloudflare Workers fixture | 66 | 0 |

The 1 difference is the `debounce.ts:205` mutant from the section on the virtual clock.

## Layout of the code

The Rust program finds, instruments, schedules and reports. The TypeScript harness runs tests in Node processes. The 2 sides exchange JSON lines over a local socket, and `harness/protocol.ts` defines the messages. The harness is embedded in the binary.

Modules in `src/`:

- `cli.rs`: the commands and their options
- `run/`, `run.rs`: the phases of `tsmutant run`, from the settings to the report
- `modules/`: file discovery, import resolution, the module graph, and the output of both builds
- `mutants/`: mutation operators, site collection, instrumentation and the step counter
- `suite/`: the names of test files and tests
- `baseline/`: reach, costs, the route of each file, and which tests are time-sensitive
- `schedule/`: the order of runs, the budgets, second runs and the trace
- `verdict.rs`: the evidence store and the verdict function
- `workers/`: worker processes, lanes and the protocol
- `cache/`: the key, the records and the reasons to store nothing
- `changes/`: the lines that `--diff` selects
- `report/`: the JSON report and the summary
- `oracle/`: plain mutants in stock vitest
- `differential/`: the `compare` command

Folders in `harness/`:

- `settings/`: reads the vitest config and names what the fast loop does not support
- `build/`: reads the manifest that the Rust side writes
- `modules/`: the module loader of the fast loop
- `realm/`: the virtual clock, pending work, and the check of global values
- `run/`: baseline and evidence runs in the fast loop
- `vitest/`: the test API of the fast loop, on top of the `@vitest/*` packages
- `stock/plugin/`: the Vite plugin that supplies the instrumented source
- `stock/pool/`: the kept worker, its renewal and its start check
- `stock/run/`: the setup file and the runs of the stock loop
- `stock/settings/`: the test files and imports, as the project's vitest sees them
- `dev/`: scripts that measure and compare parts of the harness
- `tests/`: the tests of the harness and their fixtures

## Known limits and open items

Some differences from stock vitest come from the method and stay:

- A test that reads source text, through `fn.toString()` or a `?raw` import, does not see the plain mutated source.
- The baseline decides which tests are time-sensitive. If only the mutant makes a test read a clock, its failure counts at once.
- TypeScript drops unused imports based on the original source, not on the mutated source.
- An import with a computed specifier is not in the static import closure.
- A test file with random input can have a different reach in each run, so a mutant can move between `Survived` and `NoCoverage`.

These items are open:

- **There is no option to skip static mutants.** A top-level mutant in a module that a setup file loads runs against every test file. In the OpenHands subset, 28 such mutants cause an estimated 15,000 of 30,738 runs.
- **Each load of a test file tests one mutant.** Several mutants in one load would save time, but no sound rule for this is known.
- **vitest 5 is not supported.** The kept worker depends on the private messages of vitest 4.
- **Only macOS was tested.** All measurements and checks ran on one Apple M4 Pro computer.
- **Setup files send the whole project to stock vitest,** also the test files that do not need the setup.
- **The kept worker does not cover the Cloudflare pool.** Each run there pays for the start of `workerd`, about 0.2 s.
