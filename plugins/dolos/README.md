# dolos: code similarity check

Finds contestants whose code for a problem looks alike, even after renaming,
reformatting and added comments, and lists the pairs for staff to review. The
staff guide is `website/docs/running-contests/similarity-check.md`.

The engine is a Rust port of [Dolos](https://dolos.ugent.be) (MIT, Ghent
University). It tokenizes each submission with tree-sitter, fingerprints the
token stream with k-gram winnowing, and scores every pair of contestants by the
share of fingerprints they have in common. A C or C++ program is compared with
its own `#define` macros expanded (`src/engine/expand.rs`), so code hidden
behind macros matches the plain code; headers are not read, and matched lines
still point at the lines as submitted. Checks run locally inside the server and
never call external AI services. Staff review the matches. No check changes a
verdict or score.

The port follows Dolos's method but is not byte-identical to it, so a similarity
can differ from the Dolos CLI by a few points. Grammars: C and C++ (one
grammar), Go, Java, JavaScript, Python and Rust. Other languages are compared as
plain text.

## Review submitted versions

Staff with `contest:manage` open **Similarity check** from the contest menu.
**History** lists all submitted versions, even before a check runs. Each attempt
shows its timestamp, the contestant's elapsed time, verdict, score and size in
bytes. Compare adjacent attempts or set a baseline for the same contestant and
problem. The comparison opens in Broccoli's submission comparison page. A match
on an attempt opens the corresponding reference and highlighted fragments. Dolos
collects no editor activity.

**Pairs** compares the first and last accepted versions and the earliest version
earning the highest positive score. If none passed, it includes the latest
judged attempt, or the latest attempt if none has a verdict. Each contestant
votes once per language group for common code. **Shared code** lists filtered
examples and the contestants who share at least one fingerprint in each example.

Each pair of contestants appears once per problem with its strongest match. A
decision and its note stay with the two contestants. If either submission
changes, the review shows which submissions the decision covered. A flagged pair
with changed versions returns to the review queue and retains its decision until
a reviewer updates or clears it.

## Import reference solutions

In **AI references**, choose **Add** to paste or load UTF-8 source files. Select
the problem, language and model or source. **Upload** accepts JSON from the
[reference generator](tools/reference-generator/README.md). **Import ZIP** reads
paths consisting of the contest problem label, model name and filename. One
enclosing folder is optional.

```text
A/Model one/solution.cpp
A/Model two/alternative.py
B/Model one/solution.rs
```

ZIP imports accept C, C++, Go, Java, JavaScript, Python and Rust sources. A ZIP
can hold up to 500 files, 64 KiB each, 2 MiB unpacked and 1,400 KiB compressed.
Each problem can hold up to 200 different references. A bad archive entry
rejects the whole import. The plugin never runs reference code.

After the first check, adding or deleting a reference, or editing its language
or code, queues a reference comparison for that problem. Label edits keep the
same revision. A comparison uses every submitted version through the latest
completed check and the common code that check excluded. A new check includes
later submissions. The comparison saves progress with each batch. Three
consecutive failures stop it. The previous completed comparison remains visible
until a new one finishes. Pair results are independent.

**AI matches** lists the strongest match per contestant and problem and the
number of versions that matched. The count links to **History**. A decision
covers the submission, reference and revision shown at review time. When any of
these changes, a flagged match returns to the review queue with the earlier
decision and note visible.

**AI signals** covers AI models the references do not: each AI comparison reads
the coding habits of the references and of every C or C++ submission, the
contest's profile is fitted from them once 30 references are read, and the
submissions that look most like the references are listed with the habits behind
each flag (`src/engine/habits.rs`). A comment in an assistant's voice and a copy
resubmitted with its comments stripped are listed whatever the score, and so is
any submission that holds a statement marker: a word from the
`statement_markers` setting, which the staff hide in a statement for a model to
repeat. It is a reason to read the code, not a finding.

A row is reviewed with the decision of the contestant's reference match on that
problem (`dolos_reference_review`), so the two lists never disagree. The list
exports as CSV, and **History** and the integrity timeline show each version's
flags.

The same tab lists accepted C++ submissions built like a problem's references
(`src/engine/structure.rs`). Each comparison keeps which of the problem's common
shapes, runs of 8 syntax-tree tokens, every reference and accepted submission
shows. When it finishes, it fits the references against the accepted submissions
on 20 resamples, and a submission keeps its lowest score, in spreads above the
problem's usual submission. The highest of the contest are flagged at the
`habit_flag_one_in` rate, from 3 spreads up, with the reference each is most
like.

The reference score is the larger of the two fingerprint coverage fractions.
Both programs must meet the distinct fingerprint cutoff after excluding common
code. References have their own review threshold and never contribute to
contestant pairs, groups or common code counts. A match alone cannot establish
AI use.

## Export review results

On **Pairs** or **AI matches**, choose **Export CSV**. **Filtered results**
includes every page matching the filters, search and sort. **Selected rows**
uses the checked rows across pages. **All results** includes all retained
results from the latest completed checks, including those below the flag
threshold.

The UTF-8 files use English headers. The pairs file has one row per problem and
contestant pair. The AI matches file has one row per problem and contestant with
a qualifying match. It includes the strongest match and matched version count.
Percentages range from 0 to 100. The `needs_review` column marks flagged results
still awaiting review, including those whose evidence changed after review. The
files include review notes and links to submissions. They omit source code, IP
addresses and sessions.

Dolos freezes the results when the export starts. Only the requesting staff
member can read the snapshot, which expires after 15 minutes. If selected
results have changed during a re-check, refresh and select the rows again.

## Measure a check

With the test stack and Dolos built, run the opt-in WASM benchmark from the
repository root.

```bash
E2E_SANDBOX_BACKEND=mock cargo test --locked -p dolos-e2e --test scale -- --ignored --nocapture --test-threads=1
```

The test seeds 500 and 2,000 contestants, each submitting 20 versions of about
150 lines of C++ to one problem, and adds one reference. It runs the real plugin
on a temporary database without workers. It records elapsed time and the longest
timer delivery, driving the next tick immediately so production scheduling
delays are excluded.

## Layout

| Path                    | What                                                        |
| ----------------------- | ----------------------------------------------------------- |
| `src/engine/`           | Tokenizer, winnowing, pair scoring, fragments, groups       |
| `src/archive.rs`        | ZIP import and shared language and size limits              |
| `src/reference_pass.rs` | Resumable reference comparison                              |
| `src/jobs.rs`           | The check queue, run on timers one problem at a time        |
| `src/store.rs`          | Pair list, pair detail, groups and reviews                  |
| `src/exports.rs`        | Review snapshots for CSV downloads                          |
| `src/analysis.rs`       | Submission history, reference matches and shared passages   |
| `src/references.rs`     | Reference imports and library management                    |
| `frontend/`             | Similarity page, compare view and the contest admin entries |
| `e2e/`                  | Host-side tests against a real server                       |
| `wasi-sysroot/`         | Minimal libc headers for compiling the grammars to WASM     |

## Build

```bash
just build-plugin plugins/dolos --install
```

The tree-sitter grammars are C, so building for `wasm32-wasip1` needs a clang
that can target WebAssembly. Linux distributions' clang can; Apple's Xcode clang
can't. On macOS install LLVM and point cc at it:

```bash
brew install llvm
export CC_wasm32_wasip1="$(brew --prefix llvm)/bin/clang"
export AR_wasm32_wasip1="$(brew --prefix llvm)/bin/llvm-ar"
```

`.cargo/config.toml` sets `WASI_SYSROOT` to `wasi-sysroot/`, whose headers
declare the few libc functions the grammars call. Rust's bundled wasi-libc
defines them at link time.
