# Communication problem corpus

Each directory is one communication problem as a setter writes it, judged end to
end by `plugins/communication-evaluator/e2e` (one test per problem):

- `statement.md`: the statement contestants read.
- `problem.toml`: the problem's settings (mode, processes, protocol, limits),
  its manager or interactor sources, stubs, tests and subtasks, and every
  solution with the verdict and score it must get.
- the manager (CMS conventions) or interactor (testlib conventions).
- `gen.py`: `python3 gen.py <index>` prints test `index`'s input.
- `solutions/`: correct, partial and failing solutions.

Each problem has two tests. `judges` judges the solutions any sandbox decides
alike, on the backend `E2E_SANDBOX_BACKEND` selects
(`E2E_SANDBOX_BACKEND=mock cargo test -p communication-evaluator-e2e` runs them
on host processes). `judges_on_isolate`, ignored elsewhere and run by the
sandbox CI job, judges the solutions marked `isolate = true`, whose outcome
needs isolate's CPU time or memory limits. `./run-on-isolate.sh` runs both on
isolate, three times each, with all of a problem's submissions in flight at
once, and fails a row whose language's toolchain the host lacks; elsewhere
such a row is named and left out.
