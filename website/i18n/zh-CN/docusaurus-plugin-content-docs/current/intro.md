---
slug: /
title: Broccoli
sidebar_label: 概览
sidebar_position: 1
---

# Broccoli

Broccoli 是一个用于举办 ICPC 和 IOI 比赛的在线评测系统，覆盖从第一份提交到颁奖典礼的全过程。选手可以在浏览器或终端中提交，裁判解答提问，志愿者分发气球和打印件，比赛实况通过直播播出，最后揭晓成绩。提交在 [isolate](https://github.com/ioi/isolate) 沙箱中评测。比赛赛制、编程语言、检查器以及大部分功能都是插件，可以同时扩展服务端和网页端。

请根据你的角色，从下面对应的部分开始阅读。

## 参加比赛

- **[选手命令行工具](./cli/contestant.md)** 在终端中登录、用样例测试、提交并跟进比赛。
- **[打印](./plugins/printing.md)** 让选手在浏览器中把代码发送到打印站。
- **[气球](./plugins/balloons.md)** 为配送员提供手机上的气球队列和座位图。

## 举办比赛

- **[创建比赛](./running-contests/contest-setup.md)** 和 **[比赛赛制](./running-contests/contest-formats/icpc.md)** 介绍如何创建比赛并选择规则。
- **[账号](./running-contests/accounts.md)** 介绍如何创建账号、为队伍报名和安排座位，以及如何批量修改选手。
- **[比赛日运维](./running-contests/contest-day-operations.md)** 介绍告警、暂停评测和置顶公告。**[暂停比赛](./running-contests/pausing-a-contest.md)** 和 **[调整选手时间](./running-contests/contestant-time.md)** 用来调整比赛时钟。
- **[活动审查](./running-contests/integrity-review.md)** 和 **[相似度检查](./running-contests/similarity-check.md)** 帮助你处理申诉，发现抄袭或由 AI 编写的代码。
- **[直播](./running-contests/broadcast/setup.md)** 把叠加画面放进 OBS，为导播提供导播台，为主持人提供平板提词。
- **[归档](./running-contests/archives.md)** 把比赛报告和比赛留下的一切保存在一个文件中。

## 开发插件

[入门](./building-plugins/getting-started.md)带你完成第一个插件。之后的页面介绍 HTTP 路由、提交与榜单数据源、设置项、翻译，以及用于场馆大屏和 OBS 的屏幕页面。

## 内部原理

[内部原理](./internals/judging.md)部分解释服务器如何评测、排队和隔离任务，面向参与 Broccoli 本身开发的人员。

:::note[语言]

本文档提供 English 与简体中文两个版本，可通过顶部导航栏的语言选择器切换。

:::
