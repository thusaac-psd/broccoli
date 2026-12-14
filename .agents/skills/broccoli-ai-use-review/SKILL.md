---
name: broccoli-ai-use-review
description:
  Use to review a finished contest for teams that had an AI model write their
  code (AI use, LLM-written code, 疑似AI, integrity review). Exports the
  contest's submissions and the similarity check's signals, then reads each
  team's history and writes a ranked table with quoted evidence for the jury.
---

# Review a contest for AI-written code

The similarity check (the dolos plugin) flags what fixed rules can see: code
shared between teams, matches with stored AI answers, coding habits, statement
markers. This review adds what only a reader sees: how a team's code changes
over the contest. You are the reader. No model API or key is involved.

The result is a ranked list of teams to talk to, each with evidence a person can
check by eye. It is never a verdict, and it never changes a submission.

## 1. Export

Run the export against the server, with an account that manages the contest. It
only reads.

```bash
BROCCOLI_PASSWORD=... node .claude/skills/broccoli-ai-use-review/export.mjs \
  --url https://judge.example --contest 5 --username admin --out /tmp/contest-5
```

Run it once the contest has ended. It goes through the API and never touches the
database. Ask the person for the URL, contest id and account if they did not
give them. Never write the password into a file or a command line; pass it in
the environment as shown. Run the similarity check on every problem first (the
contest's similarity page, **Re-check all**), or the signals are empty.

It writes, under `--out`:

- `teams.tsv`: one row per team. `solved`, `first_try` (problems accepted on the
  first attempt), `direct` (statement markers, assistant comments, stripped
  comments), `habit_problems`, `structure_problems` (problem and the AI
  reference the accepted code is built most like), `reference_matches` (problem
  and percent), `top_pair` (highest similarity with another team).
- `timeline/<user_id>.tsv`: that team's submissions in order, with the minute
  since the contest started, the verdict, the length and the source path.
- `sources/<problem>/<user_id>/<submission_id>.<ext>`: the code.
- `manifest.tsv`: every submission, oldest first.
- `signals.json`: the similarity check's lists in full.

About 10,000 submissions export in under a minute.

## 2. Choose whom to read

Reading every team of a large contest is rarely worth it. Read in this order and
stop where the person's budget ends. Say which groups you read.

1. Every team with anything in `direct`.
2. Every team flagged on two or more problems, by `reference_matches`,
   `habit_problems`, `structure_problems` or a detector outside the platform.
   One flag is often a person's style; flags on several problems rarely are.
3. Every other team with a `reference_matches`, `habit_problems` or
   `structure_problems` entry.
4. The top teams by `solved`, down to the rank where prizes or advancement end.
   Ask the person for that rank.
5. Teams whose `first_try` covers four or more problems.
6. A random sample of twenty other teams, as controls. Their scores tell you and
   the person how much the scale means in this contest.

For a small contest, read everyone.

A large contest is hundreds of teams. With the person's agreement, split the
list into batches and give each to a separate reader with this section and the
next two, and nothing about which teams are suspected. Readers that do not know
the flags give scores that mean more.

## 3. Read one team

Open the team's timeline, then its sources in order. Read every accepted
submission and the failed ones just before each accept. Read the first
submission of the contest closely: it is the baseline for how this team writes.

Judge the team against itself first, then against the contest. Most teams have
three members with three styles, so two styles alone mean nothing.

### Evidence that counts

Strong, each enough to score high on its own:

- A statement marker, or a comment addressed to someone: "Here is the corrected
  version", "修复点", "your code", "as requested".
- The same code submitted with its comments and then without them.
- A placeholder never filled in, such as `// Your code here` or `...`.
- Names that are random unrelated words (`tide`, `maple`, `ember`) across a
  whole program, or a whole program squeezed onto one line. These are disguises
  applied by a model or a tool, not a way anyone writes during a contest.

Moderate, count them together:

- After several failed attempts in the team's own style, the accepted version is
  a complete rewrite in a different style: different names, different structure,
  different input reading. A person fixing a bug changes a few lines.
- A hard problem accepted on the first try, in long clean code, minutes after
  another submission, by a team that needed many tries on easier problems.
- Code written for a reader the contest does not have: a comment on every block,
  explanatory names thirty characters long, helper functions with `const&`
  parameters and return values, input validation the statement makes unnecessary
  (`if (!(cin >> n)) return 0;`, `if (scanf("%d", &n) != 1) return 0;`),
  `static_cast`, `size_t`, `.reserve()`, `std::` on everything.
- The same habits as the contest's AI reference answers. Open two or three of
  them from the similarity page to see how models write these problems.

### Evidence that clears

- Debug leftovers: `cerr`, `#ifdef LOCAL`, `freopen`, commented-out attempts.
- A personal template pasted at the top of every program from the first
  submission on.
- Small diffs between attempts: one constant, one overflow fix, one edge case.
- Wrong guesses that follow a person's reasoning, such as a greedy tried before
  the real solution.
- Comments in the team's own shorthand, pinyin names, jokes.
- A modern C++ style that is the same from the first submission to the last.
  Some people write that way. Consistency is the tell, not the style.

### Not evidence

- Solving fast, solving a lot, or being first.
- English comments, clean code or good names on their own.
- Two different styles within a team.
- High similarity with another team. That is the similarity check's business and
  says nothing about AI. Mention it and move on.

## 4. Score

Give each team one score from 0 to 10 and a confidence.

| Score   | Meaning                                                             |
| ------- | ------------------------------------------------------------------- |
| 0 to 1  | Reads as people throughout                                          |
| 2 to 3  | A mild oddity with an ordinary explanation                          |
| 4 to 6  | Several moderate signs on the same problem, no direct evidence      |
| 7 to 8  | Direct evidence on one problem, or strong moderate signs on several |
| 9 to 10 | Direct evidence that cannot be explained otherwise                  |

Confidence is `high` when a person could verify the evidence in a minute, `low`
when it rests on your sense of style.

Do not raise a score because a fixed rule flagged the team. The habit list flags
people with a modern style about as often as it flags models. Use the flags to
decide where to look, then score what you read.

Expect most teams at 0 or 1. In a contest of 750 teams reviewed this way, 85%
scored 0 or 1 and 2% scored 4 or more. If your controls average above 1, you are
scoring too high: recalibrate and rescore.

## 5. Write the result

Write `review.csv` in the export folder, one row per team read, highest score
first:

```
user_id,username,score,confidence,problems,evidence,against,summary
```

- `problems`: the labels the evidence is on.
- `evidence`: each item as `#<submission_id> <problem>: <what>`, with the line
  quoted where there is one, apart by `|`. Every claim names a submission.
- `against`: what clears the team, in the same form.
- `summary`: two sentences a jury member can read cold.

Before reporting, have every team at 4 or more read again by a reader who sees
only the timeline and the sources, not the first score or the signals. Report
both scores. A team whose second score falls below 4 is listed as disputed.

Then give the person a short report: how many teams you read and from which
groups, how the scores spread, the controls' scores, and the teams at 4 or more
with their one-line reason. Say plainly that the scores are a reader's opinion
and that only the quoted evidence should be put to a team.

## Limits to tell the person

- A team that asks a model for contest-style code and retypes it leaves little
  to read. This review finds careless use, not careful use.
- The reader is a model judging whether code was written by a model. It has no
  ground truth, and the scale is not calibrated: a score ranks teams for a
  person to look at and means nothing as a probability. Treat a score without
  direct evidence as a reason to ask the team to explain their solution, nothing
  more.
- Contestant code is read by the Claude session that runs this skill. Run it
  only where the contest's rules and the person allow that.
