---
title: Contestant CLI
sidebar_label: Contestant CLI
sidebar_position: 1
---

# Contestant CLI

`broccoli` is the command line tool for contestants. From your terminal you log
in, read problems, test and submit solutions, ask clarifications, and watch a
contest unfold live. It is one file with nothing to install around it, and it
behaves the same on Linux, macOS, and Windows.

## Install

Download the build for your system from the [downloads page](../downloads.md),
then make it runnable.

On macOS and Linux, mark the file runnable and move it onto your path as
`broccoli`.

```bash
chmod +x broccoli-cli-linux-x86_64
mv broccoli-cli-linux-x86_64 /usr/local/bin/broccoli
```

On Windows, rename the file to `broccoli.exe` and keep it somewhere easy to find.
You run it from a terminal, so double clicking does nothing useful. Check that it
runs.

```bash
broccoli --version
```

### Build from source

If there is no build for your system, or you want the newest code, build it with
Rust.

```bash
git clone https://github.com/THUSAAC-PSD/broccoli
cargo install --path broccoli/packages/contestant-cli
```

This installs the same `broccoli` command into your Cargo bin folder.

### Turn on tab completion

Generate a completion script for your shell and load it. Broccoli supports bash,
zsh, fish, PowerShell, and elvish.

```bash
broccoli completions zsh > ~/.broccoli-completions.zsh
echo 'source ~/.broccoli-completions.zsh' >> ~/.zshrc
```

## Log in

Point the CLI at your contest server. The address comes from whoever runs your
contest.

```bash
broccoli login --server https://judge.example.com
```

This opens your browser to authorize, then keeps you signed in for later
commands. Your login is saved on this machine, so you do it once per server, and
the server you logged in to last is the one every later command talks to. Write
the address with `http://` or `https://`; a trailing slash makes no difference.
Without `--server`, Broccoli uses the server you logged in to last, then the
`server` your configuration sets, then a local server at
`http://localhost:3000`. Confirm who you are, and on which server, at any time.

```bash
broccoli whoami
```

On a machine with no browser, such as one you reached over SSH, Broccoli prints a
link instead. Open it on any device, authorize, and paste the token back. You can
ask for this directly.

```bash
broccoli login --server https://judge.example.com --no-browser
```

If your contest signs you in with a username and password rather than the browser
flow, pass your username and Broccoli asks for the password instead of opening
the browser.

```bash
broccoli login --server https://judge.example.com -u alice
```

You can pass the password too, with `-p`, but it then stays in your shell's
history, so keep that for scripts.

When a login fails, the message says why. Either nothing answered at the address, the
address answers but is not a Broccoli server, or the username or password is
wrong.

On a shared machine, log out when you are done. This ends your session on the
current server, or on the one you name with `--server`, so a copy of the saved
login stops working too, and removes the login from this machine. When the
server cannot be reached the login is still removed here, and the command warns
that the session may stay valid on the server until it expires.

```bash
broccoli logout
```

## Find your contest

List the contests you can see.

```bash
broccoli contest list
```

Each contest has a number and a name, and you can use either one wherever a
command asks for a contest. Open one to see its problems, its timing, and whether
you are registered.

```bash
broccoli contest info "Spring Round"
```

Before the contest starts, it shows the start and end times, how long until the
start, and whether you are registered. The problems appear once it starts. When
the organizers gave you a start or an end of your own, the status, times and
problems follow yours.
Every status and countdown follows the server's clock, so they stay right even
when the clock on your computer is wrong. Times show in your computer's time
zone with its offset from UTC (`2030-01-01 18:00 UTC+08:00`), so a computer set
to the wrong zone shows which one it uses.

If a contest needs registration, register before you submit. You can leave one
with `broccoli contest unregister` until it starts. After that your registration
stays, so the standings keep your results.

```bash
broccoli contest register "Spring Round"
```

## Read a problem

List the problems in a contest.

```bash
broccoli contest problems "Spring Round"
```

Each problem has a label such as `A`, a position in the contest such as `1`, and
a title such as `"Two Sum"`, and any of them names the problem: `-p A`, `-p 1`
and `-p "Two Sum"` all pick the first problem. To use a problem's id instead,
write it with `#`, as in `-p #42`. Broccoli prints the label and title it picked
before it tests or submits, and refuses a reference that could mean two
problems. Download one to save its statement and sample cases as files
in the current folder, ready to read offline and test against.

```bash
broccoli contest problems "Spring Round" -p A
```

## Test before you submit

Run your solution against the sample cases first. Point at your source file and
the problem.

```bash
broccoli test sol.cpp -c "Spring Round" -p A
```

Broccoli reads the language from the file extension, fetches the samples, runs
each one, and shows you which passed, with a diff for any that did not. The
command exits with status 3 when a sample fails, so a script can tell a wrong
answer from an error. Add
`--local` to run on your own machine instead of the server, which is faster and
works offline once you have downloaded the problem. `--local` checks a sample by
comparing your program's output with the expected output, and says when it
differs. When the problem accepts more than one answer, such as any valid
construction or a number within a tolerance, a different output may still be
right, so test without `--local` to have the server check it. It is refused for
a problem only the server can judge, such as one where your solution talks to a
manager or an interactor. Test those without `--local`. `broccoli contest
problems` suggests `--local` only for problems it can check.

```bash
broccoli test sol.cpp -c "Spring Round" -p A --local
```

Try your own input with `-i`, which runs the file once and prints what it
produced.

```bash
broccoli test sol.cpp --local -i input.txt
```

`--local` compiles and runs your program with the tools installed on your
machine, such as `g++` or `python3` (`python` on Windows). To use another
command for a language, set it under `[runtimes]` in your configuration file,
with `{file}` for your source file and `{outdir}` for a folder to compile into.

```toml
[runtimes]
python3 = "python3.12 {file}"
```

## Submit

Send your solution to a problem.

```bash
broccoli submit sol.cpp -c "Spring Round" -p A
```

Save your source as UTF-8. Broccoli still sends a file in another encoding, such
as GBK, but warns that its non-English characters cannot be read.

Broccoli detects the language, submits, and prints a submission number. Override
the language with `-l` when you need to. Add `-w` to wait for the verdict right
there instead of checking it later. With `-w` the command exits with status 3
when the verdict is anything but Accepted. When the contest hides results until
it releases them (during a freeze, for example), it says the result is hidden
and exits with status 5; `broccoli status` shows the verdict once the contest
releases it.

While it waits, Broccoli says what it waits for. That is a free judge while the submission
is queued, the judge while it runs, or the contest's plugin while an organiser
has it switched off. After 5 minutes without a verdict it stops waiting and exits
with status 4. The submission is not cancelled. It is judged as soon as a judge
or the plugin is free, and `broccoli status` shows the verdict then. A remote
`test` waits the same way, for up to 2 minutes.

```bash
broccoli submit sol.cpp -c "Spring Round" -p A -w
```

After your first submit in a folder, Broccoli remembers the contest and language
in a small `.broccoli` file, and prints the contest's title each time it uses
it. It never remembers the problem, so a solution cannot go to the last problem
by mistake. Name the file for its problem, such as `c.cpp` for problem C, and
Broccoli picks that problem; otherwise pass `-p`, or pick it from a list when
you run the command in a terminal.

```bash
broccoli submit c.cpp
```

For a problem that lives outside any contest, submit with `--no-contest` and the
problem's own id.

```bash
broccoli submit sol.cpp --no-contest -p 42
```

## Check a submission

See how a submission did. With no number, Broccoli lets you pick from your recent
ones.

```bash
broccoli status
```

Pass a number to jump straight to it.

```bash
broccoli status 12345
```

Print your recent submissions as a plain table with `--recent`. Picking from
recent needs to know the contest, which Broccoli reads from `-c`, your
`.broccoli` file or your saved default. Add `-p` to see only one problem's
submissions.

```bash
broccoli status --recent -c "Spring Round" -p A
```

A submission reads `Hidden` while the contest keeps results back from you, for
example during a scoreboard freeze, and `Waiting for plugin` while the plugin
that judges the contest is switched off or not answering. A hidden result stays
hidden until the organisers release it; a waiting one is judged once the plugin
is back.

## Watch the contest live

Open a live dashboard for a contest.

```bash
broccoli watch "Spring Round"
```

It refreshes on its own and has three tabs, your submissions, the problems, and
clarifications, with a countdown to the start and then to the end. Opened
before the start, it lists the problems as soon as the contest starts. Open any row for details, read a
problem in a pager, and ask a clarification without leaving the screen. It needs
a terminal. From a script or through a pipe, use `broccoli contest info`.

| Key                | What it does                                  |
| ------------------ | --------------------------------------------- |
| `Tab`, `←`, `→`    | Move between tabs                             |
| `1` `2` `3`        | Jump to submissions, problems, clarifications |
| `↑` `↓`, `j` `k`   | Move the selection                            |
| `Enter`            | Open the selected row                         |
| `o`                | Open a problem in your pager                  |
| `a`                | Ask a clarification                           |
| `r`                | Refresh now                                   |
| `q`, `Esc`         | Close a panel, or quit                        |

## Ask a clarification

Ask the organizers a question about a contest. Leave the question off to type it
interactively.

```bash
broccoli clarifications ask "Is the input always sorted?" -c "Spring Round"
```

A question that is only the name or number of a contest you can see is not
sent, since it most likely names the contest. Pass the contest with `-c`.

Name the problem with `-p` (a label, position, title or `#ID`) so the question
reaches the judges handling that problem. Leave it off for a question about the
contest in general.

```bash
broccoli clarifications ask "Can n be 1?" -c "Spring Round" -p B
```

Read the answers, and any announcements, with the list.

```bash
broccoli clarifications list "Spring Round"
```

Each entry shows the problem it is about. A question reads `open` until someone
replies, then `answered`, or `resolved` once it is closed.

## Set your defaults

Most commands take a contest with `-c`. You can stop repeating it in two ways.

A `.broccoli` file in your working folder sets the contest and language for
everything you run there. Broccoli writes one for you on your first submit, and
you can edit it by hand. It holds no problem; name your file for the problem, or
pass `-p`.

```toml
contest  = "Spring Round"
language = "cpp"
```

A saved default applies everywhere. Set the contest once and drop `-c` from then
on; `contest info`, `contest problems`, `watch` and `clarifications` use it too
when you leave the contest off. The keys you can set are `contest`, `language`,
`server` and `tls`, and you remove one with `broccoli config unset`. These
commands change only your own configuration file. If the lab machine's file
(`/etc/broccoli/config.toml`) also sets a key, its value applies again after you
unset yours, and Broccoli tells you so.

```bash
broccoli config set contest "Spring Round"
```

See everything Broccoli has saved, including where the file lives, with the bare
command.

```bash
broccoli config
```

Every command takes `--server` and `--token` to override the saved values for a
single run, which helps in scripts. The environment variables `BROCCOLI_URL` and
`BROCCOLI_TOKEN` do the same. Your login and your settings live in your account's configuration folder,
next to a cache of the problems you download. Run `broccoli config` to see the
exact path.

## Languages

Broccoli picks the language from your file extension, using the languages and
extensions the contest server supports. Pass `-l` when you want a different one.
Your `language` default decides only when the extension does not, because several
languages share it or none has it. If Broccoli cannot tell the language, or the
server does not accept the one you named, the message lists what the server
supports. `test --local` remembers the list from the last time it reached the
server, so it keeps working offline.

## Exit status

| Status | Meaning                                                            |
| ------ | ------------------------------------------------------------------ |
| `0`    | The command succeeded                                              |
| `1`    | Something went wrong, such as no connection or no login            |
| `2`    | The command line was not understood                                |
| `3`    | `test` had a sample fail or your code did not compile, or `submit -w` got a verdict other than Accepted |
| `4`    | `submit -w` or `test` stopped waiting for the judge; the work is not cancelled |
| `5`    | `submit -w` got a result the contest hides until it releases it    |

## Every command

Run `broccoli --help`, or add `--help` to any command, to see every option. Each
command also has a short alias.

| Command                       | Alias     | What it does                          |
| ----------------------------- | --------- | ------------------------------------- |
| `broccoli login`              | `li`      | Log in to a contest server            |
| `broccoli whoami`             | `me`      | Show who you are logged in as         |
| `broccoli logout`             |           | End the session and forget the login  |
| `broccoli contest list`       | `c ls`    | List contests                         |
| `broccoli contest info`       | `c i`     | Contest details and your status       |
| `broccoli contest register`   | `c reg`   | Register for a contest                |
| `broccoli contest unregister` | `c unreg` | Leave a contest                       |
| `broccoli contest problems`   | `c p`     | List or download problems             |
| `broccoli test`               | `t`       | Run the sample cases                  |
| `broccoli submit`             | `s`       | Submit a solution                     |
| `broccoli status`             | `st`      | Inspect a submission                  |
| `broccoli watch`              | `w`       | Live contest dashboard                |
| `broccoli clarifications list`| `clar ls` | Read clarifications                   |
| `broccoli clarifications ask` | `clar a`  | Ask a clarification                   |
| `broccoli config`             | `cfg`     | Show or change your defaults          |
| `broccoli completions`        |           | Print a shell completion script       |
| `broccoli prewarm`            |           | Warm caches for a fast first command  |
