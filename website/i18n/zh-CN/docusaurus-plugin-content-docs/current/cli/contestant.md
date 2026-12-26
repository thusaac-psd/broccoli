---
title: 参赛者命令行工具
sidebar_label: 参赛者命令行工具
sidebar_position: 1
---

# 参赛者命令行工具

`broccoli` 是面向参赛者的命令行工具。你可以在终端中登录、阅读题目、测试并提交解答、提出疑问，并实时观看比赛的进行。它是单个文件，无需在其周围安装任何其他东西，并且在 Linux、macOS 和 Windows 上的行为完全一致。

## 安装

从[下载页面](../downloads.md)下载适合你系统的构建，然后让它可执行。

在 macOS 和 Linux 上，将文件标记为可执行，并将其移动到你的可执行路径中，命名为 `broccoli`。

```bash
chmod +x broccoli-cli-linux-x86_64
mv broccoli-cli-linux-x86_64 /usr/local/bin/broccoli
```

在 Windows 上，将文件重命名为 `broccoli.exe`，并放在便于查找的位置。你需要从终端运行它，双击不会有任何用处。确认它能运行。

```bash
broccoli --version
```

### 从源码构建

如果没有适合你系统的构建，或者你想要最新的代码，可以使用 Rust 来构建。

```bash
git clone https://github.com/THUSAAC-PSD/broccoli
cargo install --path broccoli/packages/contestant-cli
```

这会把同一个 `broccoli` 命令安装到你的 Cargo bin 目录中。

### 启用 Tab 补全

为你的 shell 生成补全脚本并加载它。Broccoli 支持 bash、zsh、fish、PowerShell 和 elvish。

```bash
broccoli completions zsh > ~/.broccoli-completions.zsh
echo 'source ~/.broccoli-completions.zsh' >> ~/.zshrc
```

## 登录

将命令行工具指向你的比赛服务器。服务器地址由比赛的组织者提供。

```bash
broccoli login --server https://judge.example.com
```

这会打开浏览器进行授权，随后让你在后续命令中保持登录状态。你的登录信息会保存在本机，因此每个服务器只需登录一次，而之后的所有命令都会使用你最近一次登录的服务器。地址需要以 `http://` 或 `https://` 开头，末尾是否带斜杠没有区别。如果不带 `--server`，Broccoli 依次使用你最近一次登录的服务器、配置中的 `server`，最后是位于 `http://localhost:3000` 的本地服务器。你可以随时确认自己的身份以及所在的服务器。

```bash
broccoli whoami
```

在没有浏览器的机器上，例如你通过 SSH 连接的机器，Broccoli 会改为打印一个链接。在任意设备上打开它，完成授权，然后把令牌粘贴回来。你也可以直接要求使用这种方式。

```bash
broccoli login --server https://judge.example.com --no-browser
```

如果你的比赛使用用户名和密码登录，而不是浏览器流程，传入用户名，Broccoli 就会提示你输入密码，不再打开浏览器。

```bash
broccoli login --server https://judge.example.com -u alice
```

也可以用 `-p` 直接传入密码，但密码会留在 shell 的历史记录里，因此只建议在脚本中使用。

登录失败时，提示会说明原因：该地址没有任何服务应答、该地址有应答但不是 Broccoli 服务器，或者用户名或密码错误。

在共用的机器上，用完后请退出登录。这会结束你在当前服务器（或你用 `--server` 指定的服务器）上的会话，使保存的登录信息的副本也随之失效，并删除本机保存的登录信息。若无法连接服务器，本机的登录信息仍会被删除，命令会提醒你该会话在服务器上可能一直有效，直到过期。

```bash
broccoli logout
```

## 找到你的比赛

列出你能看到的比赛。

```bash
broccoli contest list
```

每场比赛都有一个编号和一个名称，在任何需要指定比赛的地方，两者都可以使用。打开其中一场，查看它的题目、时间安排，以及你是否已报名。

```bash
broccoli contest info "Spring Round"
```

比赛开始之前，它会显示开始和结束时间、距离开始还有多久，以及你是否已报名。比赛开始后才会列出题目。如果组织者为你单独设置了开始或结束时间，状态、时间和题目都以你自己的为准。所有状态和倒计时都以服务器的时钟为准，因此即使你电脑上的时钟不准，它们也是正确的。时间按你电脑的时区显示，并标出与 UTC 的偏移（`2030-01-01 18:00 UTC+08:00`），因此时区设置错误的电脑也能看出它用的是哪个时区。

如果某场比赛需要报名，请在提交之前先报名。退出比赛的方式相同，使用 `broccoli contest unregister`。

```bash
broccoli contest register "Spring Round"
```

## 阅读题目

列出一场比赛中的题目。

```bash
broccoli contest problems "Spring Round"
```

每道题都有一个标号（例如 `A`）、在比赛中的位置（例如 `1`）和一个标题（例如 `"Two Sum"`），其中任意一个都能指代该题：`-p A`、`-p 1` 和 `-p "Two Sum"` 都选中第一道题。若要使用题目的 id，请加上 `#`，例如 `-p #42`。Broccoli 会在测试或提交之前打印它选中的标号和标题，并拒绝可能指向两道题的写法。下载某道题，会把它的题面和样例保存为当前目录中的文件，方便离线阅读并据此测试。

```bash
broccoli contest problems "Spring Round" -p A
```

## 提交前先测试

先用样例测试你的解答。指向你的源文件和题目。

```bash
broccoli test sol.cpp -c "Spring Round" -p A
```

Broccoli 会根据文件扩展名识别语言，获取样例，逐个运行，并告诉你哪些通过了，对未通过的给出差异对比。有样例未通过时，命令以状态码 3 退出，脚本可以据此区分答案错误与其他错误。加上 `--local` 可以在你自己的机器上运行而不是服务器上，这样更快，并且在你下载题目之后可以离线进行。`--local` 通过比较你的程序输出与期望输出来检查样例，不一致时会提示输出与样例不同。如果题目接受多种答案（例如任意一种合法构造，或允许误差的小数），与样例不同的输出也可能是对的，请不带 `--local` 测试，由服务器检查。对只能由服务器评测的题目（例如你的程序要与管理器或交互器通信的题目）会被拒绝：这类题目请不带 `--local` 测试。`broccoli contest problems` 只对它能检查的题目建议 `--local`。

```bash
broccoli test sol.cpp -c "Spring Round" -p A --local
```

使用 `-i` 尝试你自己的输入，它会运行一次该文件并打印其产生的输出。

```bash
broccoli test sol.cpp --local -i input.txt
```

`--local` 使用你机器上安装的工具编译和运行程序，例如 `g++`、`python3`（Windows 上是 `python`）。如果某种语言要换用其他命令，请在配置文件的 `[runtimes]` 中设置，用 `{file}` 表示源文件，用 `{outdir}` 表示存放编译结果的目录。

```toml
[runtimes]
python3 = "python3.12 {file}"
```

## 提交

把你的解答发送到某道题。

```bash
broccoli submit sol.cpp -c "Spring Round" -p A
```

源代码请保存为 UTF-8 编码。其他编码（例如 GBK）的文件仍会提交，但 Broccoli 会提示其中的中文等字符无法识别。

Broccoli 会识别语言，完成提交，并打印一个提交编号。需要时用 `-l` 覆盖语言。加上 `-w` 可以当场等待评测结果，而不必之后再查看。使用 `-w` 时，若结果不是 Accepted，命令以状态码 3 退出。如果比赛在公布之前隐藏结果（例如封榜期间），命令会提示结果已隐藏并以状态码 5 退出；比赛公布结果后，用 `broccoli status` 即可看到评测结果。

等待期间，Broccoli 会说明在等什么：提交排队时等空闲的评测机，运行时等评测机评测，组织者关闭了比赛的插件时等该插件。5 分钟内没有结果时，它停止等待并以状态码 4 退出。提交不会被取消：评测机或插件一有空就会评测它，之后用 `broccoli status` 即可看到结果。远程 `test` 也以同样方式等待，最多 2 分钟。

```bash
broccoli submit sol.cpp -c "Spring Round" -p A -w
```

在某个目录中首次提交之后，Broccoli 会把比赛和语言记录在一个小小的 `.broccoli` 文件里，之后每次用到时都会打印比赛标题。它从不记录题目，以免把代码误交到上一道题。用题号给文件命名（例如 C 题用 `c.cpp`），Broccoli 就会提交到那道题；否则请加上 `-p`，在终端中运行时也可以从列表里选择。

```bash
broccoli submit c.cpp
```

对于不属于任何比赛的独立题目，使用 `--no-contest` 和该题自身的 id 来提交。

```bash
broccoli submit sol.cpp --no-contest -p 42
```

## 查看提交

查看某次提交的结果。不带编号时，Broccoli 让你从最近的提交中选择。

```bash
broccoli status
```

传入编号可以直接跳到它。

```bash
broccoli status 12345
```

使用 `--recent` 把你最近的提交以纯文本表格打印出来。从最近提交中选择需要知道是哪场比赛，Broccoli 会从 `-c`、你的 `.broccoli` 文件或你保存的默认值中读取。加上 `-p` 只看某一道题的提交。

```bash
broccoli status --recent -c "Spring Round" -p A
```

比赛暂不向你公布结果时（例如封榜期间），提交显示为 `Hidden`；评测该比赛的插件被关闭或无法响应时，提交显示为 `Waiting for plugin`。隐藏的结果会一直隐藏，直到组织者公布；等待中的提交会在插件恢复后评测。

## 实时观看比赛

为一场比赛打开实时面板。

```bash
broccoli watch "Spring Round"
```

它会自动刷新，包含三个标签页，分别是你的提交、题目和疑问，并带有倒计时，先倒数到开始，再倒数到结束。在比赛开始前打开时，比赛一开始就会列出题目。打开任意一行查看详情，在分页器中阅读题目，并且无需离开界面即可提出疑问。它需要在终端中运行：在脚本中或通过管道时，请使用 `broccoli contest info`。

| 按键               | 作用                       |
| ------------------ | -------------------------- |
| `Tab`、`←`、`→`    | 在标签页之间切换           |
| `1` `2` `3`        | 跳转到提交、题目、疑问      |
| `↑` `↓`、`j` `k`   | 移动选择                   |
| `Enter`            | 打开选中的一行             |
| `o`                | 在分页器中打开题目         |
| `a`                | 提出疑问                   |
| `r`                | 立即刷新                   |
| `q`、`Esc`         | 关闭面板，或退出           |

## 提出疑问

就某场比赛向组织者提问。省略问题内容则进入交互式输入。

```bash
broccoli clarifications ask "Is the input always sorted?" -c "Spring Round"
```

如果问题内容恰好只是你能看到的某场比赛的名称或编号，它不会被发送，因为这多半是在指定比赛。请用 `-c` 指定比赛。

用 `-p` 指定题目（题号、序号、标题或 `#ID`），问题就会送到负责这道题的裁判那里。如果是关于整场比赛的问题，省略即可。

```bash
broccoli clarifications ask "Can n be 1?" -c "Spring Round" -p B
```

用列表查看回答以及任何公告。

```bash
broccoli clarifications list "Spring Round"
```

每一条都会标出它针对的题目。提问在有人回复前显示为 `open`，回复后显示为 `answered`，处理完毕后显示为 `resolved`。

## 设置你的默认值

大多数命令通过 `-c` 指定比赛。你可以用两种方式避免重复输入。

工作目录中的 `.broccoli` 文件会为你在该目录下运行的所有命令设定比赛和语言。Broccoli 会在你首次提交时为你写入一个，你也可以手动编辑它。它不包含题目：请用题号给文件命名，或加上 `-p`。

```toml
contest  = "Spring Round"
language = "cpp"
```

保存的默认值则在任何地方生效。设置一次比赛，之后就可以省略 `-c`；省略比赛时，`contest info`、`contest problems`、`watch` 和 `clarifications` 也会使用它。可设置的键是 `contest`、`language`、`server` 和 `tls`，用 `broccoli config unset` 移除其中一个。这些命令只修改你自己的配置文件。如果机房机器的配置文件（`/etc/broccoli/config.toml`）也设置了某个键，你移除自己的值之后，它的值会重新生效，Broccoli 会提示你这一点。

```bash
broccoli config set contest "Spring Round"
```

用不带参数的命令查看 Broccoli 保存的全部内容，包括文件所在的位置。

```bash
broccoli config
```

每个命令都接受 `--server` 和 `--token`，用于在单次运行中覆盖保存的值，这在脚本中很有用。环境变量 `BROCCOLI_URL` 和 `BROCCOLI_TOKEN` 的作用相同。你的登录信息和设置保存在你账户的配置目录中，旁边还有你下载的题目缓存。运行 `broccoli config` 查看确切路径。

## 语言

Broccoli 根据你的文件扩展名，按照比赛服务器支持的语言及其扩展名来识别语言。想用其他语言时，加上 `-l`。只有扩展名无法确定语言时（多种语言共用同一扩展名，或没有语言使用它），才会使用你的 `language` 默认值。如果 Broccoli 无法判断语言，或者服务器不接受你指定的语言，提示会列出服务器支持的语言。`test --local` 会记住上一次连上服务器时得到的语言列表，因此离线时也能使用。

## 退出状态码

| 状态码 | 含义                                                    |
| ------ | ------------------------------------------------------- |
| `0`    | 命令成功                                                |
| `1`    | 出现错误，例如无法连接或尚未登录                        |
| `2`    | 命令行无法解析                                          |
| `3`    | `test` 有样例未通过或代码编译失败，或 `submit -w` 的结果不是 Accepted |
| `4`    | `submit -w` 或 `test` 停止等待评测；提交并未取消        |
| `5`    | `submit -w` 的结果被比赛隐藏，直到比赛公布              |

## 全部命令

运行 `broccoli --help`，或在任意命令后加上 `--help`，即可查看每个选项。每个命令还有一个简短的别名。

| 命令                          | 别名      | 作用                       |
| ----------------------------- | --------- | -------------------------- |
| `broccoli login`              | `li`      | 登录到比赛服务器           |
| `broccoli whoami`             | `me`      | 显示你当前的登录身份       |
| `broccoli logout`             |           | 结束会话并删除登录信息     |
| `broccoli contest list`       | `c ls`    | 列出比赛                   |
| `broccoli contest info`       | `c i`     | 比赛详情与你的状态         |
| `broccoli contest register`   | `c reg`   | 报名一场比赛               |
| `broccoli contest unregister` | `c unreg` | 退出一场比赛               |
| `broccoli contest problems`   | `c p`     | 列出或下载题目             |
| `broccoli test`               | `t`       | 运行样例                   |
| `broccoli submit`             | `s`       | 提交解答                   |
| `broccoli status`             | `st`      | 查看某次提交               |
| `broccoli watch`              | `w`       | 实时比赛面板               |
| `broccoli clarifications list`| `clar ls` | 阅读疑问                   |
| `broccoli clarifications ask` | `clar a`  | 提出疑问                   |
| `broccoli config`             | `cfg`     | 显示或修改你的默认值       |
| `broccoli completions`        |           | 打印 shell 补全脚本        |
| `broccoli prewarm`            |           | 预热缓存以加快首次命令     |
