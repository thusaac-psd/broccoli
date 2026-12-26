---
title: 提交动态
sidebar_label: 提交动态
sidebar_position: 3
---

# 提交动态

直播叠加层会滚动显示最新的提交。任何比赛插件都可以用同一种格式提供提交动态（run feed），叠加层无需知道比赛类型就能读取：同一个滚动条在 ICPC 比赛和 IOI 比赛上都能使用。这个格式是 `broccoli_server_sdk::run_feed::RunFeed`，插件把它作为一个 `GET` 路由的 JSON 响应体返回。

## 格式

```json
{
  "held_back": false,
  "runs": [
    {
      "id": 4182,
      "user_id": 57,
      "username": "team_ana",
      "display_name": "Team Ana",
      "problem_id": 12,
      "label": "B",
      "contest_seconds": 13800,
      "at_seconds": 13800,
      "status": "judged",
      "accepted": true,
      "verdict": "Accepted",
      "first_solve": true
    }
  ]
}
```

当排行榜此刻正在对该查看者隐藏结果时，`held_back` 为 `true`：排行榜已封榜且有封榜期间的提交，或者反馈等级不向该查看者显示任何题目的分数。`runs` 是最新的提交，最新的在前，或者其中一页（见[分页](#分页)）。

每条提交包含以下字段。插件不知道或查看者无权看到的字段会从 JSON 中省略，而不是返回 `null`。

| 字段 | 类型 | 含义 |
| --- | --- | --- |
| `id` | number | 提交的 id，用于在结果到达时区分各条提交。 |
| `user_id`、`username`、`display_name` | number、string、string | 选手。没有显示名时 `display_name` 为 `username`。 |
| `problem_id`、`label` | number、string | 题目及其在比赛中的编号。 |
| `language` | string，可选 | 提交所用的语言，按比赛中的名称。 |
| `contest_seconds` | number | 提交时间，按选手自己的比赛时钟计的整秒数，因此选手的延迟开始或单独暂停会影响它。 |
| `at_seconds` | number | 提交时间，按比赛本身的时钟计的整秒数，只扣除全场暂停。判断一次提交过去了多久时使用它。 |
| `status` | `"pending"` 或 `"judged"` | 评测中为 `pending`，结果对该查看者隐藏时也是 `pending`。 |
| `accepted` | bool，可选 | 该提交通过了这道题。只出现在已评测的提交上。 |
| `verdict` | string，可选 | 评测结果，出现在显示评测结果的比赛的已评测提交上。 |
| `score` | number，可选 | 这次提交计入后该题在排行榜上的分数，出现在按题目计分的比赛的已评测提交上。 |
| `first_solve` | bool，可选 | 该提交是这道题的一血。为 false 时省略。 |
| `disqualified` | bool，可选 | 该选手已被取消资格：提交照常显示并加以标记，不计入榜单。为 false 时省略。 |

`pending` 的提交从不带有 `accepted`、`verdict`、`score` 或 `first_solve`，所以叠加层照提交所带的字段绘制，就不会显示排行榜隐藏的结果。

## 提供提交动态

用 SDK 的类型构造提交动态，并作为路由的响应体返回：

```rust
use broccoli_server_sdk::prelude::*;
use broccoli_server_sdk::run_feed::{FeedRun, RunFeed, RunStatus};

let feed = RunFeed {
    held_back: false,
    runs: vec![FeedRun {
        id: 4182,
        user_id: 57,
        username: "team_ana".into(),
        display_name: "Team Ana".into(),
        problem_id: 12,
        label: "B".into(),
        contest_seconds: 13_800,
        at_seconds: 13_800,
        status: RunStatus::Judged,
        accepted: Some(true),
        verdict: Some(Verdict::Accepted),
        score: None,
        first_solve: true,
        disqualified: false,
    }],
    more: false,
};
Ok(PluginHttpResponse {
    status: 200,
    body: Some(serde_json::to_value(&feed)?),
    per_viewer: false,
})
```

把路由声明为 `spectator`，让直播密钥可以读取；并声明 `shared`，让同一类查看者共用一份响应：

```toml
[[server.routes]]
method = "GET"
path = "/api/plugins/icpc/contests/{contest_id}/runs"
contest = "{contest_id}"
contest_type = "icpc"
handler = "api_runs"
access = "spectator"
shared = { max_age_ms = 2000, query = ["user_id", "after"] }
```

每条提交的显示方式要与排行榜向同一查看者显示的完全一致；对无法查看完整排行榜的查看者拒绝提供提交动态，因为它会列出每个提交过的选手。除了 `after_judging`，还要在 `after_submission` 钩子中发布排行榜的变化（见[实时更新](./live-updates.md)），这样新提交一到，叠加层就会把它显示为 `pending`。提交动态的开销应只取决于它的长度，而不是比赛的规模：先读出最新的提交，再只读取这些提交需要的数据。直播密钥每秒可能读取四次。

## 隐藏结果

排行榜可能要隐藏的结果，读取时就用 `broccoli_server_sdk::sealed::Sealed` 封存。封存的结果不能序列化，只能通过 `open` 读取，而 `open` 会先询问该查看者的 `ResultsGate`。这样，忘记处理封榜的路由无法通过编译，而不会把结果泄露到直播中：

```rust
struct Row {
    id: i32,
    created_ms: i64,
    verdict: Sealed<Verdict>,
}

// `gate` 实现了 `ResultsGate<i64>`：只显示封榜前的提交。
let shown: Option<&Verdict> = row.verdict.open(&gate, &row.created_ms);
```

请根据比赛阶段、查看者和封榜设置，在一处构造 `gate`，并传给每个读取结果的路由。可以参考 ICPC 插件的 `BoardGate`。

## 分页

需要读取每一条提交的程序（比如导出工具）用 `?after=<提交 ID>` 分页读取提交动态：返回 ID 大于它的提交，ID 小的在前，最多 `PAGE_RUNS`（500）条。从 `after=0` 开始，只要这一页带有 `"more": true`，就用拿到的最后一个 ID 继续读。每条提交在分页里的显示与最新提交列表中完全一致，所以分页不会向查看者泄露提交动态隐藏的结果。

用 `run_feed::after_of(&req.query)` 读取游标，对它拒绝的值返回 `400`。先在游标之后的全部提交上（至少比一页多一条）构建提交动态，再用 `RunFeed::page_after(after)` 截出这一页，它负责排序、限制条数并设置 `more`。在共享读取的 `query` 里声明 `after`，否则主机会在处理函数看到之前丢掉它：

```toml
shared = { max_age_ms = 2000, query = ["user_id", "after"] }
```

直播画面在 `/api/v1/p/T/api/plugins/T/contests/{contest_id}/runs` 读取比赛的提交动态，其中 `T` 既是比赛类型也是插件 id，并在收到 `T.board` 主题时重新读取；详见[直播画面从哪里读取](./board-feeds.md#直播画面从哪里读取)。

## 内置的提交动态

ICPC 插件提供
`GET /api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/runs`。已评测的提交带有 `accepted` 和 `verdict`，每道题的一血带有 `first_solve`。封榜期间，封榜后的提交在揭榜前一直是 `pending`，此时 `held_back` 为 `true`。提交不带 `score`。

IOI 插件提供
`GET /api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/runs`。已评测的提交带有 `score`，即这次提交计入后该题在排行榜上的分数，而不是这次提交本身的分数；当该分数达到题目满分时带有 `accepted`。提交不带 `verdict` 或 `first_solve`。在不显示题目分数的反馈等级下，所有提交都是 `pending`，`held_back` 为 `true`。

两者都支持用 `after` 分页。

IOI 的提交动态只向能查看完整 IOI 排行榜的人开放。当 `scoreboard_visibility = admins_only` 时，比赛结束前只有工作人员能查看，所以直播密钥会得到 `403`，此类比赛进行期间 IOI 直播不显示任何内容。
