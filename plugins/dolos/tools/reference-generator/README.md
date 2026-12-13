# dolos reference generator

Writes AI solutions to a contest's problems for the similarity check to compare
contestants against. It calls a model's API, so it runs on a machine with
internet access, never on the contest server.

1. On the contest's similarity page, open **AI references** and choose
   **Problems for the generator**. That downloads the problems as JSON.
2. Run the generator:

   ```bash
   pnpm install
   ant auth login   # or set ANTHROPIC_API_KEY
   pnpm --filter @broccoli/dolos-reference-generator generate -- \
     --problems contest-12-problems.json --out claude.json
   ```

   Any OpenAI-compatible API works too. DeepSeek, for example:

   ```bash
   OPENAI_API_KEY=... pnpm --filter @broccoli/dolos-reference-generator generate -- \
     --provider openai --base-url https://api.deepseek.com --model deepseek-chat \
     --problems contest-12-problems.json --out deepseek.json
   ```

3. Back on **AI references**, choose **Upload** and pick the files it wrote.
   Then re-check the problems.

`--help` lists the options: the languages, how many solutions per problem, which
problems, and how many requests run at once. Each solution is asked for in one
of three styles (a bare request, a student's request, a request for an
explanation and code) so the references cover more of what contestants get back.
The output is rewritten after every answer and a rerun skips what it holds, so
an interrupted run picks up where it stopped.

With Anthropic models that support it, requests opt into the server-side refusal
fallback (`server-side-fallback-2026-07-01`), so a declined request is answered
by another model instead of failing.
