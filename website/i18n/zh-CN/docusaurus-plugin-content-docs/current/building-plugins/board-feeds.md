---
title: 榜单数据源
sidebar_label: 榜单数据源
sidebar_position: 4
---

# 榜单数据源

直播叠加层要绘制比赛的榜单。任何比赛插件都可以用同一种格式提供榜单，叠加层不必知道比赛类型就能绘制，和读取[提交数据源](./run-feeds.md)一样。格式是
`broccoli_server_sdk::board_feed::BoardFeed`，作为一个 `GET`
路由的 JSON 响应体提供。

## 格式

```json
{
  "held_back": true,
  "holds_from_seconds": 14400,
  "full": true,
  "problems": [
    { "id": 12, "label": "A" },
    { "id": 13, "label": "B" }
  ],
  "rows": [
    {
      "rank": 1,
      "user_id": 57,
      "username": "team_ana",
      "display_name": "Team Ana",
      "members": ["Ana", "Bo"],
      "solved": 1,
      "penalty_minutes": 41,
      "cells": [
        {
          "status": "solved",
          "first_solve": true,
          "rejected": 1,
          "solved_minute": 21
        },
        { "status": "pending", "rejected": 4, "pending": 1 }
      ]
    }
  ]
}
```

| 字段                 | 类型       | 含义                                                                               |
| -------------------- | ---------- | ---------------------------------------------------------------------------------- |
| `held_back`          | bool       | 榜单当前对该查看者隐藏了部分结果，比如封榜时。                                     |
| `holds_from_seconds` | 整数，可选 | 榜单开始隐藏结果的比赛时间（秒），在隐藏进行中或即将开始时提供。叠加层据此倒计时。 |
| `full`               | bool       | `rows` 包含所有队伍。为 false 时至多只包含查看者自己的一行。                       |
| `problem_results_hidden` | bool，可选 | 榜单不向该查看者公开各题结果：无论队伍是否提交过，每个格子都是 `untried`，直播画面会注明结果未公开，而不是照格子统计。为 false 时省略。 |
| `problems`           | 数组       | 按榜单顺序排列的题目：`id`、`label`，比赛开始后带 `name`（题目标题），计分赛制还带 `max_score`（格子的满分）。 |
| `rows`               | 数组       | 按榜单顺序排列的所有队伍：先按排名，再排未排名的队伍。                             |
| `penalty`            | 对象，可选 | 按时间和罚时排名的赛制中，一次错误提交的代价：`minutes_per_try`（每次的罚时分钟数）和 `compile_error_counts`（编译错误是否算一次错误提交）。自行根据提交排名的读取方需要它才能得出与榜单一致的顺序。 |
| `rank`               | 整数，可选 | 队伍名次。榜单不排名的队伍（如被取消资格的队伍）省略。                             |
| `members`            | 数组，可选 | 队伍成员，按名单顺序。为空时省略。                                                 |
| `organization`       | 字符串，可选 | 队伍所属的学校或单位（`contest_user.organization`）。                            |
| `short_name`         | 字符串，可选 | 位置不够时显示的队名简称，如窄列或字幕条（`contest_user.short_name`）。           |
| `logo_hash`          | 字符串，可选 | 队伍所属学校校徽的内容哈希（`contest_user.logo_hash`）。直播画面凭直播密钥从 `/api/v1/contests/{id}/team-images/{hash}` 读取。 |
| `photo_hash`         | 字符串，可选 | 队伍合影的内容哈希（`contest_user.photo_hash`），读取方式相同。 |
| `solved`             | 整数，可选 | 通过题数，用于计通过题数的赛制。                                                   |
| `penalty_minutes`    | 整数，可选 | 罚时（分钟），用于计罚时的赛制。                                                   |
| `score`              | 数字，可选 | 总分，用于按分数计的赛制。                                                         |
| `disqualified`       | bool，可选 | 队伍已被取消资格。为 false 时省略。                                                |
| `cells`              | 数组       | 每道题一格，顺序与 `problems` 一致。                                               |

格子的 `status` 取值：

| `status`   | 含义                                   |
| ---------- | -------------------------------------- |
| `untried`  | 未尝试。                               |
| `solved`   | 已通过。                               |
| `partial`  | 得分但未满分，用于按分数计的赛制。     |
| `rejected` | 已尝试未通过，所有结果均可见。         |
| `pending`  | 未通过，且有对该查看者隐藏结果的提交。 |

格子还带有 `rejected`（被拒绝的提交数，已通过的格子为通过前的次数）和
`pending`（结果对该查看者隐藏的提交数），为 0 时省略。格子还可能带有
`first_solve`、`solved_minute`（通过时的比赛分钟，按队伍自己的计时）和
`score`（该题在榜单上的得分）。叠加层自行决定画出多少：封榜时 48 px 的榜单格只画
`pending`，队伍卡片则两个数都画。

## 提供数据源

用你自己的榜单给同一查看者的那些行来构建数据源，这样两者不会不一致；路由声明为
`spectator` 和 `shared`，与提交数据源相同。在 `after_submission` 和
`after_judging`
中通知榜单变化（[实时更新](./live-updates.md)），让叠加层立即读取。

## 直播画面从哪里读取

导播插件的直播画面只凭比赛类型找到比赛的数据源，因此请在它查找的位置提供。类型为 `T` 的比赛，从 id 同为 `T` 的插件读取：

| 内容 | 地址与主题 |
| --- | --- |
| 榜单数据源 | `GET /api/v1/p/T/api/plugins/T/contests/{contest_id}/board` |
| 提交动态 | `GET /api/v1/p/T/api/plugins/T/contests/{contest_id}/runs` |
| 变更主题 | `T.board`，面向比赛受众发布 |

请用插件自己的 id 注册比赛类型，并在上述路径提供这两个路由。放在其他地址的数据源不会被读取：直播画面在那里找不到数据，会显示空画面，且不会在直播中报错。在直播画面地址后加 `#check` 可以查看它能否读到榜单和提交动态。

## 内置的数据源

ICPC 插件提供
`GET /api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/board`，由
`/standings` 给同一查看者的行构建。行带有 `solved` 和 `penalty_minutes`，不带
`score`。封榜时 `held_back` 为 true，`holds_from_seconds`
为封榜开始时间（封榜前也提供，直到揭榜），封榜期间尝试的格子为
`pending`。`public_standings` 关闭时，直播密钥读到 `full: false`，没有任何行。

IOI 插件提供 `GET /api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/board`，由
`/scoreboard` 给同一查看者的行构建。行带有 `score`，不带 `solved` 和
`penalty_minutes`；满分的格子为 `solved`，得部分分为 `partial`，零分为
`rejected`，均带 `score`，每道题带
`max_score`。只有一次提交且仍在评测中的队伍显示
`untried`，这次提交由提交数据源提供。IOI 榜单不会为揭榜保留结果，因此
`held_back` 始终为 `false`。反馈级别不显示各题得分时，`problem_results_hidden` 为 `true`，所有格子都是
`untried`；`scoreboard_visibility` 为 `admins_only` 时，比赛结束前直播密钥读到
`full: false`，没有任何行。
