---
title: Communication problems
sidebar_label: Communication problems
sidebar_position: 5
---

# Communication problems

In a communication problem the contestant's program does not read a test and
print an answer. It talks to a manager that you write, and the manager decides
the score. Interactive problems in the Codeforces style and the two run tasks of
IOI and CMS are both communication problems.

## Set up the problem

When you create or edit a problem, choose **Interactive** or **Communication**.
Both types share the **Communication** settings. For either type, use
**Manager Protocol** to choose a CMS manager or a testlib interactor.
Switching between the two types keeps all your settings.
The type only sets the name contestants see on the problem, so match it to
the protocol. Use **Interactive** for a testlib interactor and
**Communication** for a CMS manager.

| Setting | What it does |
| --- | --- |
| Manager Protocol | `cms` for a CMS manager, `testlib` for a Codeforces testlib interactor |
| Manager Source Files | Your manager, plus any header it includes such as `testlib.h`. The first file decides the language it is compiled in |
| Manager Language | The language the manager is compiled in, `cpp` by default |
| Number of Contestant Processes | How many copies of the contestant's program run at once, from 1 to 10 |
| Communication Mode | `redirect` gives each copy the channels as its standard input and output. `fifo_args` passes their paths as arguments |
| Manager Time Limit and Manager Memory Limit | The manager's own limits, 30 seconds and 512 MiB by default |

The problem's time and memory limits apply to each copy of the contestant's
program. Files you add under **Grader and header files** for a language, such as a
grader that defines `main`, are compiled together with every contestant's
submission in that language.

## A CMS manager

The manager reads the test on its standard input. For contestant copy `i` it
gets two FIFO paths as arguments. Argument `2i + 1` is the one it writes to that
copy, argument `2i + 2` the one it reads from it. It prints the score, a number
from 0 to 1, as the first line of its standard output, and what it writes to
standard error is shown to the contestant as the message.

```cpp
#include <csignal>
#include <cstdio>

int main(int argc, char** argv) {
    signal(SIGPIPE, SIG_IGN);
    FILE* to = fopen(argv[1], "w");
    FILE* from = fopen(argv[2], "r");
    long long secret;
    scanf("%lld", &secret);
    // ... talk to the contestant through `to` and `from` ...
    printf("1\n");
    fprintf(stderr, "correct\n");
    return 0;
}
```

A score of 1 is Accepted. A lower score is Wrong Answer, and an IOI contest
records the score as a fraction of the test's points, so a manager can award
partial credit.

Ignore `SIGPIPE` as above, read with a bound such as `%15s`, and treat a failed
read as the contestant giving up. A contestant can stop at any moment, and a
manager that dies writing to it or reads an endless line into memory fails as
the problem's own fault.

In `redirect` mode each copy also gets its number, from 0, as its last
argument, so a two run task tells its encoder from its decoder. In `fifo_args`
mode its arguments are the path it reads, the path it writes and then its
number.

## A testlib interactor

Set **Manager Protocol** to `testlib` to use an interactor written for
Codeforces with `registerInteraction`. Broccoli provides `testlib.h`; upload
your own beside the interactor only to use a different version. The
interactor runs as `interactor input.txt tout.txt`, reads the test from
`inf`, reads the contestant's output from `ouf` and writes to the contestant
on its standard output. A testlib interactor serves exactly one contestant, so
the number of contestant processes must be 1.

Its exit code is the verdict, as with a testlib checker. No checker runs after
it. Whatever it writes to `tout.txt` is not read, so the interactor decides the
verdict itself.

| The interactor ends with | Verdict |
| --- | --- |
| `quitf(_ok, ...)` | Accepted |
| `quitf(_wa, ...)` or `quitf(_pe, ...)` | Wrong Answer |
| `quitp(0.5, ...)` | the score it names, Accepted when it is 1 |
| `quitf(_fail, ...)` | System Error that stands, marked as the problem's failure |

## Verdicts

The contestant's own failure decides first, whenever it happens, even after
the manager has its verdict and even when the manager fails after it. A copy
that crashes, kills itself with a signal (`SIGKILL` included) or exits with a
nonzero code gets Runtime Error, one that runs past its time limit gets Time
Limit Exceeded, and one that runs past its memory limit gets Memory Limit
Exceeded. Otherwise the manager's verdict stands.

* A contestant that forgets to flush its output waits for a reply that never
  comes and gets Time Limit Exceeded.
* A contestant still running when the manager ends, for example one that
  ignores `-1` after too many queries and keeps writing, is stopped, and the
  manager's verdict stands. The manager ending never shows the contestant an
  end of input or a broken pipe first.
* A contestant that writes faster than the manager reads waits for the
  manager, in every language. In JavaScript this holds for
  `fs.writeSync(1, ...)` and `process.stdout.write` alike.
* A contestant that leaves before the interaction is over gets the verdict the
  manager gives, Wrong Answer when it scores nothing.

A contestant's time is its own CPU time. Time spent waiting for the manager
does not count, so a slow manager never pushes a contestant over its limit. The
manager always outlives its contestants, so it can give a verdict after any of
them runs out of time. A manager that computes for so long that a contestant
waiting on it reaches its wall-clock limit fails as the problem's own fault.

## A broken manager

A manager that fails to compile (its compiler rejects it or spends its whole
CPU time limit on it), crashes, exits with a nonzero code, runs out of its own
time or memory, or ends without printing a score fails every submission the
same way.
Such a submission ends as a System Error that stands, marked as the problem's
failure, and it is not judged again. Fix the manager and rejudge the problem.
A failure of the judging machine is judged again on its own.
