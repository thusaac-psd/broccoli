---
title: 比赛归档
sidebar_label: 比赛归档
sidebar_position: 6
---

# 比赛归档

归档是一个 `.zip` 文件，包含一场比赛留下的全部数据。建议在每个比赛日结束后导出一份并妥善保存。归档无需 Broccoli 即可在任何电脑上打开。

导出需要比赛导出权限，管理员角色默认拥有该权限。

## 导出

1. 在管理侧边栏中打开 **归档**。
2. 点击 **导出比赛**。
3. 勾选要导出的比赛。列表按开始时间从新到旧排列，较早的比赛可通过搜索框查找。一个归档最多包含 50 场比赛，同一天的多场比赛可以放在一个文件中。
4. 如需保留赛务人员处理申诉和诚信审查所用的记录，勾选 **包含登录记录**。只有可查看选手活动的账号（管理员角色默认可以）才会看到此选项。
5. 点击 **开始导出**。

导出在服务器后台进行，列表会显示进度，导出期间可以离开此页面。数千名选手的比赛大约需要一分钟。状态变为 **可下载** 后，点击下载按钮即可。

归档是某一时刻的快照，导出开始后才评测完成的提交不会包含在内，因此请在评测全部结束后再导出。

## 关停比赛服务器之前

比赛工作人员侧边栏中的 **赛后报告** 汇总了选手的提交情况：每道题的尝试人数、通过人数、首杀时间、各评测结果的提交数，以及比赛期间的提交趋势。仍在评测的提交单独显示，被取消资格的选手只单独计数，不计入其他数据。线上赛和线下机房赛均可使用，适用于所有赛制。查看报告需要比赛管理权限。

点击 **导出报告并归档**，会保存 `contest-<id>-report.zip`，同时开始归档这场比赛。报告包含：

```text
summary.csv                   比赛信息、时间和总计
verdicts.csv                  各题按评测结果统计的提交数，含合计行
submissions-over-time.csv     每个时段的提交数，分为通过、未通过和评测中
submissions-over-time.svg     提交趋势图，另附 .png 版本
ranking.csv                   最终排行榜（赛制提供榜单时）
```

报告在浏览器中生成，机房断网也能导出。没有比赛导出权限时，按钮只导出报告。请等归档状态变为 **可下载** 并下载后，再关停服务器。

## 归档内容

```text
README.txt
contests/<id>-<title>/
    contest.json              settings, plugins switched on or off, plugin settings, the problem list and attachments
    participants.csv          the roster, with each account's roles
    problems.csv              label, title and folder of each problem
    submissions.csv           one line per submission, as it was judged last
    clarifications.jsonl      questions and announcements, with their replies
    pauses.jsonl              each pause: when, who paused and resumed it, and why
    participant_pauses.jsonl  each pause of one contestant's own clock
    time_adjustments.jsonl    each change of a contestant's time
    disqualifications.jsonl   each disqualification and reinstatement: who, when and why
    data/participants.jsonl   every participant's full record
    data/submissions.jsonl    every submission's full record
    data/judgements.jsonl     every judging of every submission, rejudges included
    data/test_results.jsonl   every test result of every judging
    data/code_runs.jsonl      custom runs, with their sources and inputs
    data/code_run_results.jsonl
    data/submission_feedback.jsonl
    data/clarification_templates.jsonl
    sources/<user>/<submission>-<problem>/<file>
    plugins/<plugin>/         what each plugin keeps for the contest
    attachments/              files attached to the contest as a whole
problems/<id>-<title>/
    problem.json              settings, plugins switched on or off, plugin settings, tests and attachments
    statement.md
    tests/001-<label>.in, .out
    checker/
    attachments/
    additional-files/
manifest.json
SHA256SUMS
```

CSV 文件可以用 Excel 等表格软件打开。`.jsonl` 文件每行是一条 JSON 记录。所有时间均为 UTC。

归档不含密码，也不含标记为密钥的插件设置，manifest 中会列出所有被略去的密钥。

### 登录记录

勾选 **包含登录记录** 导出的归档，每场比赛还会包含：

```text
contests/<id>-<title>/activity/
    account_events.jsonl        参赛者在比赛开始前一小时至结束后一小时内的登录、登录失败、
                                退出、会话失效与地址变化，含每次的 IP 与浏览器
    submission_addresses.jsonl  每次提交来自的 IP 与会话
```

这些就是比赛活动审查页面所显示的记录。它们属于个人信息，因此只有可查看选手活动的账号才能下载此类归档，列表中会标注 **含登录记录**。不含登录记录的归档不包含任何 IP 地址。服务器与评测机的日志不在任何归档中：它们保存在各台机器上，请随部署备份一同保存。

插件会把自己的数据写入 `plugins/` 目录，例如 [代码查重](./similarity-check.md) 会保存查重结果和复核结论。归档不含榜单，请用 **导出报告并归档** 保存，榜单在报告的 `ranking.csv` 中。某个插件无法响应，或未在执行导出的服务器上运行时，归档仍会生成，列表中会显示指明该插件的警告。

## 校验归档

`SHA256SUMS` 记录了每个文件的校验值。解压后，在归档目录中运行以下命令。

```bash
sha256sum -c SHA256SUMS
```

每一行都应以 `OK` 结尾。`manifest.json` 记录了同样的校验值和文件大小，以及格式版本、服务器版本和导出人。

## 删除归档

点击该行的删除图标。服务器上的文件会被删除，已下载的副本不受影响。删除仍在进行的导出会中止该导出。
