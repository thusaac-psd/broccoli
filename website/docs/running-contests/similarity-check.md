---
title: Similarity check
sidebar_label: Similarity check
sidebar_position: 6
---

# Similarity check

The similarity check compares the code every contestant submitted for a problem
and ranks the pairs that look alike. It finds copies even after variables are
renamed, comments are added or the layout is changed, because it compares the
structure of the program rather than its text. It is a port of
[Dolos](https://dolos.ugent.be) and runs inside your Broccoli server, so no code
leaves your network.

Results are flags for you to review. The check never changes a verdict, a score
or the scoreboard.

## Run a check

Open the contest, then choose **Similarity check** under **Actions**. The same
entry is in the contest's menu on the admin **Contests** page.

Choose **Check all**, or open the **Problems** tab and choose **Check** on one
problem. A check runs in the background and the page fills in
when it finishes, usually within a minute.

By default every problem is checked once the contest ends, so the results are
waiting for you after the last submission. Check again after a rejudge or when
late submissions arrive. A new check replaces the old results and keeps every
review you made.

For each contestant the check uses their latest accepted submission to the
problem, or their latest submission when none was accepted. Submissions are
compared only with others in the same language. C and C++ count as one
language, so a C solution pasted into C++ is still found.

Programs shorter than about 17 lines are not compared by default. On a short
problem most contestants write the same obvious program, so independent
solutions look as alike as copies and a score between them says nothing. To
catch straight pastes on easy problems anyway, set **Flag short programs at**,
described under [Settings](#settings).

## Review the flagged pairs

The **Pairs** tab opens on the flagged pairs nobody has reviewed yet, most
similar first. Each pair shows the two contestants, the problem and three
numbers.

| Number | What it means |
| --- | --- |
| Similarity | how much of one program is found in the other, from 0% to 100%. It is the larger of the two shares, so a program pasted into a longer one still scores high. Code that many contestants write counts for less |
| Longest match | the length of the longest stretch the programs share in the same order |
| Overlap | how much matching code the two programs share in total |

Choose **Compare** to see both programs side by side. Each matching stretch has
its own colour, and the list on the left jumps to it in both programs. Then
record what you decided.

1. **Mark copied** when the pair was copied.
2. **Mark not copied** when the code is similar for an innocent reason, such as
   a short problem with one obvious solution.
3. **Unreview** to undo either.

You can add a note for other organizers. To review many pairs at once, tick them
and use the bar that appears above the list.

Use the filters to show one problem, a review status or a lower similarity, and
the search box to find a contestant or a problem by name.

## Find groups

The **Groups** tab joins contestants who are linked by flagged pairs. When three
or more contestants share one solution, they show as one group rather than as
several separate pairs. Choose a name to see that contestant's pairs.

## Compare with AI solutions

A contestant who pastes what an AI tool wrote has no partner to be paired
with, so the pair list cannot show them. Add the solutions AI tools write for
your problems as references, and every check also compares each contestant
with them.

### Write the references

Writing references calls AI models over the internet, so it runs on a computer
with internet access, Node.js 22 and pnpm, not on the contest server. On the
similarity page, open **AI references** and choose **Generate with AI**. The
dialog walks through three steps and shows the commands for this contest, ready
to copy for macOS, Linux or Windows.

1. Choose **Problems for the generator**. This downloads the contest's problems
   and statements as a JSON file.
2. Run the commands. Set the API key of each AI you have. The generator asks
   every AI whose key is set and skips the rest.

   ```bash
   export ANTHROPIC_API_KEY=...
   export DEEPSEEK_API_KEY=...
   pnpm --filter @broccoli/dolos-reference-generator generate -- \
     --problems ~/Downloads/contest-12-problems.json \
     --pdf ~/Downloads/statements.pdf --pdf-password "PASSWORD" \
     --out ~/Downloads/contest-12-references.json
   ```

   It writes three solutions per problem, AI and language, in the two
   languages contestants used most, asking the way contestants would.
3. Back on **AI references**, choose **Upload** and pick the file. Then check
   the problems again.

| AI | Key |
| --- | --- |
| Claude | `ANTHROPIC_API_KEY` |
| ChatGPT | `OPENAI_API_KEY` |
| DeepSeek | `DEEPSEEK_API_KEY` |
| Qwen | `DASHSCOPE_API_KEY` |
| Kimi | `MOONSHOT_API_KEY` |
| GLM | `ZHIPU_API_KEY` |
| Gemini | `GEMINI_API_KEY` |

The models and addresses come from `providers.json` in the generator's folder.
Edit it to change a model or add another AI with an OpenAI compatible API.

When a problem's statement on the platform only points to a PDF, the generator
takes the statement from the PDF you pass with `--pdf`, finding each problem
by its title. It prints where each statement came from. To check them before
spending anything, run it with `--write-statements statements.json` instead of
`--out`. That writes each problem's statement to a file you can correct and
pass back with `--statements statements.json`.

Uploading the same solution twice adds it once, so a rerun or a second upload
is safe. A problem holds up to 200 references.

To add solutions by hand, such as ones you asked a chatbot for, choose **Add**.
Paste one solution, or choose code files. Each file's language comes from its
extension.

### Review the matches

The **AI matches** tab lists each contestant whose code is close to a
reference, with the reference it is closest to. Similarity means the same as
for a pair, and the same **Flag at** setting flags a match. **Compare** shows
the submission beside the reference. Mark it **AI code** or **Not AI code**.

A match is a strong lead, not proof. A model writes a different program
each time and contestants edit what they get, so a contestant with no match
may still have used AI.

## Settings

The check reads the **Similarity check** settings of the dolos plugin. You can
set them for the whole server or for one contest, as described in
[Plugin settings](./plugin-settings.md).

| Setting | Default | What it does |
| --- | --- | --- |
| Check after the contest ends | on | checks every problem once the contest ends |
| Flag at | 65% | pairs at least this similar are flagged for review |
| Keep pairs from | 30% | pairs less similar than this are not kept at all |
| Ignore shared code above | 20% | code found in more than this share of submissions, and in more than 10 of them, is ignored, such as starter code or a template many contestants use. A group of 10 or fewer contestants sharing code is never ignored. 100% turns this off. AI references never count towards the share |
| Short programs | 17 lines | programs shorter than about this are short. 0 makes no program short |
| Flag short programs at | 0% | pairs and AI matches with a short program are kept only at or above this similarity. 0% leaves short programs out. 95% catches straight pastes, but on an easy problem honest solutions can reach it too, so review each one |

Automatic checks cover contests that ended in the last 48 hours, so turning the
plugin on does not check every past contest.
