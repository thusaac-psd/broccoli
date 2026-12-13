# dolos reference generator

Writes AI solutions to a contest's problems for the similarity check to compare
contestants against. It calls a model's API, so it runs on a machine with
internet access, never on the contest server.

1. On the contest's similarity page, open **AI references** and choose
   **Generate with AI**. The dialog shows these steps with the commands for that
   contest, ready to copy. Choose **Problems for the generator** to download the
   problems as JSON.
2. Set the API key of each AI you have, and run the generator:

   ```bash
   pnpm install
   export ANTHROPIC_API_KEY=...
   export DEEPSEEK_API_KEY=...
   pnpm --filter @broccoli/dolos-reference-generator generate -- \
     --problems ~/Downloads/contest-12-problems.json \
     --pdf ~/Downloads/statements.pdf --pdf-password "PASSWORD" \
     --out ~/Downloads/contest-12-references.json
   ```

   It runs every AI in [`providers.json`](./providers.json) whose key is set
   (Claude, ChatGPT, DeepSeek, Qwen, Kimi, GLM, Gemini) and skips the rest. Edit
   that file to change a model or add any OpenAI-compatible API, or pass
   `--providers` with a file of your own. `--provider` and `--model` run one AI
   from the flags instead.

3. Back on **AI references**, choose **Upload** and pick the file it wrote. Then
   re-check the problems. Uploading the same solution twice adds it once.

## Statements in a PDF

Contests that hand out statements as a PDF often leave the platform's statement
as "see the PDF". For each such problem the generator takes the statement from
`--pdf` (with `--pdf-password` when it is locked), finding each problem by its
title, and falls back to the whole PDF text when it cannot find a title. It
prints where each statement came from.

To check the statements before spending anything, run with
`--write-statements statements.json` instead of `--out`. It writes a JSON object
from problem label to statement; correct it and pass it back with
`--statements statements.json`, which wins over the platform and the PDF. A
problem with no statement anywhere is skipped, never asked about by title alone.

`--help` lists the options: the languages, how many solutions per problem, which
problems, and how many requests run at once. Each solution is asked for in one
of three styles (a bare request, a student's request, a request for an
explanation and code) so the references cover more of what contestants get back.
The output is rewritten after every answer and a rerun skips what it holds, so
an interrupted run picks up where it stopped.

With Anthropic models that support it, requests opt into the server-side refusal
fallback (`server-side-fallback-2026-07-01`), so a declined request is answered
by another model instead of failing.
