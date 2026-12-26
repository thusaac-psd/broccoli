---
title: Importing problems
sidebar_label: Importing problems
sidebar_position: 5
---

# Importing problems

A problem prepared on another system arrives as a package, a ZIP archive that
holds its tests, statements, limits and checker. Import packages instead of
retyping a problem. Each package is read and shown first, so you see what it
becomes before anything is created.

## Open the import page

On the problem list, choose Import packages beside Create problem. On a
contest's problem list the same button imports straight into that contest, and
each problem takes the next free label. The button shows only when an enabled
plugin reads some package format and you may create problems. The Problem
packages plugin that ships with Broccoli reads three formats.

| Format | What to export |
| --- | --- |
| Polygon | On Polygon or Codeforces, open Packages, build a Full package and download the Linux ZIP. |
| ICPC, Kattis and DOMjudge | A ZIP of the problem folder holding `problem.yaml` or `domjudge-problem.ini` and `data/`. |
| CMS (Italian format) | A ZIP of the task folder holding `task.yaml`, `input/` and `output/`. |

A Polygon standard package leaves out the tests a generator makes and the
answers of every test, so it cannot import. Build a Full package.

## Review each package

Drop one ZIP or a whole set onto the page. Each package gets a card with its
title, limits, tests and samples, subtasks, problem type, checker format and
statement language. A limit in italics is one the package does not set, so the
default of 1 second and 256 MB applies. An ICPC package without a memory limit
gets that format's usual 2048 MiB, or your server's maximum when that is lower.

The card lists what needs your attention. The preview runs the checks the
import runs, including those of the plugins whose settings the package fills
in, so a package without errors imports.

- An error means the package cannot import as it is, for example a test
  without an answer, or a problem that Broccoli cannot judge as the package
  means it. That covers ICPC problems that are interactive or ask for output
  files, tests with command-line arguments or extra files, and scoring rules
  no subtask method matches.
- A checker or interactor written for another system is an error too: a Kattis
  output validator, a CMS checker, a CMS manager without its source, or a
  checker in a language other than C or C++. Port it to testlib and import the
  package again.
- A warning means it imports, but something works differently here, such as a
  missing time limit that falls back to the default.

Show details lists the test groups and their points, the checker source, the
files compiled with solutions, the attachments and the plugin settings the
package fills in.

## Choose what applies to all of them

Practice rules decide how submissions outside a contest are judged, for every
problem imported at once. On a contest's page they start as the contest's own
rules when those judge practice.

Statement language appears when the packages hold statements in more than one
language. A package with a statement in that language imports it, and the rest
import the one they have. A card offers its own choice when its package holds
several.

## Import

Turn off a card's Import switch to leave it out, then choose Import. Problems
are created one at a time. A package that fails stays on the page with the
reason and a Try again button, and the others are not affected. Each problem is
created whole or not at all, with its tests, statement, attachments and
settings.

Importing a single package without warnings opens its editor. After a batch, or
a package with warnings, the page stays and each card links to its editor,
which opens in a new tab. Leaving the page during an import stops the packages
that have not started.

If the server stops answering, a package shows Unknown: it may have been
imported, so look for it in the problem list before importing it again.

## What a package becomes

| In the package | In Broccoli |
| --- | --- |
| Tests and answers | Test cases, labelled as the package numbers them |
| Sample tests | Sample test cases, worth no points |
| Groups or subtasks with points | Subtasks in the IOI plugin's settings. Groups without tests are left out. |
| Polygon group dependencies, ICPC `require_pass` | The subtasks each subtask depends on |
| ICPC `test_group.yaml` and `testdata.yaml` | Each group's points and scoring method, and the checker's tolerances |
| Fractional points | Whole points for each test that keep the total, or a warning when the total itself is not whole |
| Tests without points | 100 points shared equally |
| A testlib checker (Polygon) | The `testlib` checker format with the checker, `testlib.h` and the headers it includes as its source |
| No checker | `tokens` for Polygon and CMS, `tokens-case-insensitive` for ICPC unless the problem is case sensitive |
| ICPC float tolerances | `tokens-float` with the tolerances in the standard checkers' settings |
| A CMS manager | The `communication` problem type with the manager compiled from the package |
| A testlib interactor (Polygon) | The `interactive` problem type with the interactor, `testlib.h` and the headers it includes as its manager, run as a testlib interactor |
| Graders, stubs and their headers, ICPC `include/` | Additional files compiled with solutions |
| ICPC `attachments/` | Attachments, linked from the end of the statement |
| Statements in LaTeX or Markdown | Markdown statements, with their images as attachments |
| A PDF statement only | The PDF as an attachment, linked from the statement |

A Polygon interactor runs here as it does on Polygon. The **Manager Protocol**
setting is set to testlib interactor, with one solution process talking over
its standard input and output. If the package also has a checker, the
interactor's own verdict decides, so make sure the interactor judges the
answer.

File names inside a ZIP are read as UTF-8, and as GB18030 when they are not
valid UTF-8, so archives made on Chinese Windows keep their names. The same
holds for a ZIP of test cases you upload to a problem.
