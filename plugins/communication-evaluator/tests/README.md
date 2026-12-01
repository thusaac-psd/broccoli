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

On the mock sandbox
(`E2E_SANDBOX_BACKEND=mock cargo test -p communication-evaluator-e2e`) the
programs run as host processes, so the solutions marked `isolate = true` (CPU
time and memory limits) are left out. `./run-on-isolate.sh` judges every
solution on isolate, three times each, with all submissions in flight at once.
