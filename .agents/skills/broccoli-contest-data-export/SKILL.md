---
name: broccoli-contest-data-export
description:
  Use to prepare a contest's data from Broccoli for someone outside the
  organising team - researchers, a problem archive, or a sharing request - with
  contestants pseudonymised and nothing sent without the person's say. Trigger
  on data export, anonymise, 脱敏, dataset, sharing submissions, or a request
  for a contest's problems and solutions.
---

# Exporting contest data for others

Start from the in-app archive of the contest
(`website/docs/running-contests/archives.md`), or from a restored backup if the
archive is incomplete. Never query the production database for this.

## Agree the scope first

Write down with the person, before producing anything:

- who receives it and what they will do with it;
- which contests and problems;
- which fields: sources, verdicts, times, test results, clarifications,
  rankings;
- whether problems go too (statements, tests, checkers, interactors), and
  whether the setters agreed;
- what is pseudonymised and what is dropped.

## Building it

- **Pseudonymise contestants**: replace usernames, names, schools and team names
  with stable random ids. Keep the mapping in a separate file that does not
  travel with the export.
- **Exclude staff**: drop submissions by admins, judges and testers; they are
  not contestant data.
- **Redact inside sources only where agreed**, and only comments and string
  literals (names and schools often sit there). Verify the code is otherwise
  unchanged: strip comments from the original and the redacted file and compare,
  and compile a sample of the redacted sources.
- **Problems**: take them from the archive's `problems/` folders (statement,
  `problem.json`, tests in judging order, checker, interactor and any shared
  headers they include). A statement that only existed as an encrypted PDF needs
  the PDF and its password from the person.
- Write a README stating the scope, the fields and how pseudonyms were made, and
  a `SHA256SUMS`.

## Handing over

Put the export where the person can review it. The person sends it; do not
upload it to any outside service yourself.

## Gotchas

- Clarifications, client issue reports and logs carry names and addresses; leave
  them out unless the scope asks for them, and then pseudonymise.
- Pseudonymise consistently across contests in one export, or a contestant's
  history cannot be followed.
- Rankings with school names can re-identify contestants even with pseudonyms.
