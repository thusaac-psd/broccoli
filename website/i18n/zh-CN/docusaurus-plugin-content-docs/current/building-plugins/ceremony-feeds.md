---
title: 颁奖数据源
sidebar_label: 颁奖数据源
sidebar_position: 5
---

# 颁奖数据源

颁奖仪式会把封榜后的榜单逐个揭晓。举办颁奖的比赛插件可以和[榜单数据源](./board-feeds.md)一样，用同一种格式把颁奖进度提供给直播叠加层，让直播画面在台上揭晓的同一刻显示结果。格式是
`broccoli_server_sdk::ceremony_feed::CeremonyFeed`，作为一个 `GET`
路由的 JSON 响应体提供。

## 格式

```json
{
  "started": true,
  "ended": false,
  "problems": [{ "id": 12, "label": "A" }],
  "rows": [
    {
      "user_id": 57,
      "username": "team_ana",
      "display_name": "Team Ana",
      "solved": 1,
      "penalty_minutes": 41,
      "cells": [{ "status": "pending", "pending": 1 }],
      "position": 2
    },
    {
      "rank": 3,
      "user_id": 58,
      "username": "team_bo",
      "display_name": "Team Bo",
      "solved": 1,
      "penalty_minutes": 60,
      "cells": [{ "status": "solved", "solved_minute": 40 }],
      "position": 3,
      "award": { "id": "bronze", "tier": 3, "label_key": "icpc.ceremony.award.bronze" }
    }
  ],
  "focus": { "user_id": 57, "moment": "armed", "problem": 0 }
}
```

| 字段       | 类型         | 含义                                                                                         |
| ---------- | ------------ | -------------------------------------------------------------------------------------------- |
| `started`  | bool         | 颁奖已开始。开始前 `rows` 是查看者看到的榜单，不带 `rank`。                                  |
| `ended`    | bool         | 所有结果都已揭晓，`rows` 即最终榜单。                                                        |
| `problems` | 数组         | 按榜单顺序排列的题目，与榜单数据源相同。                                                     |
| `rows`     | 数组         | 参与颁奖的所有队伍，按当前名次排列。每行是一行榜单数据，另加 `award`。                       |
| `rank`     | 整数，可选   | 队伍的最终名次。名次确定前省略。                                                             |
| `position` | 整数，可选   | 按目前已揭晓的结果，队伍在榜单上的位置（从 1 开始）；按赛制成绩相同的队伍位置相同，与实时榜单的排名方式一致。颁奖开始前是它在榜单上的位置。没有位置的队伍省略。 |
| `award`    | 对象，可选   | 最终名次获得的奖项，宣布后提供：`id`、`tier`（1 为最高）和 `label_key`（插件的奖项名称翻译键）。`awarded` 时该队伍必须带有它。 |
| `focus`    | 对象，可选   | 上一次操作针对的队伍：`user_id`、`moment`，揭晓某道题时还有 `problem`（在 `problems` 中的下标）。 |

`moment` 的取值：

| `moment`   | 含义                               |
| ---------- | ---------------------------------- |
| `armed`    | 某道题即将揭晓，榜上仍显示为待定。 |
| `revealed` | 该题已揭晓，队伍移到新名次。       |
| `placed`   | 队伍名次已确定。                   |
| `awarded`  | 已宣布队伍获得的奖项。             |

## 如何提供

只根据主持端最后一次操作及之前的步骤生成数据：揭晓某个结果的那一步操作之前，行上不带 `rank` 和 `award`，格子也不会揭开。颁奖开始时就固定好要揭晓的榜单和步骤，颁奖途中有重测也不会打乱直播画面上的榜单。路由的访问权限与榜单相同，变化时在 `T.ceremony` 主题上通知（[实时更新](./live-updates.md)）。通知不带任何内容，叠加层会重新读取数据，因此每位查看者看到的不会超出路由允许的范围。

## 叠加层从哪里读取

和榜单一样，比赛类型为 `T` 的比赛，从 id 为 `T` 的插件读取：`GET /api/v1/p/T/api/plugins/T/contests/{contest_id}/ceremony`。找不到该路由时，叠加层不提供颁奖场景。

## 内置的数据源

ICPC 插件提供其滚榜功能使用的颁奖进度。主持端页面开始颁奖时会固定要揭晓的榜单和步骤，之后每按一次就推进一步。关闭 `public_standings` 时，直播密钥读不到任何行。奖项为 `gold`、`silver` 和 `bronze`，数量由主持端设定，只发给有过题的队伍。宣布没有奖牌的队伍时，奖项为 `first_solve`；没有设金牌时，冠军的奖项为 `champion`。
