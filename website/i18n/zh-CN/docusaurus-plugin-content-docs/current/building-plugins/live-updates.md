---
title: 实时更新
sidebar_label: 实时更新
sidebar_position: 3
---

# 实时更新

比赛页面会定时轮询所显示的内容。管理员开启实时更新后，页面还会与服务器保持一条连接，在内容变化时收到通知，立即重新读取，平时只需偶尔轮询。插件可以通知页面它的某个视图发生了变化，插件前端也可以监听这些通知。

事件不携带任何内容，只有一个主题（topic）。页面通过插件自己的路由读取变化，因此每个查看者看到的只是这些路由允许其看到的内容。无论如何页面都会继续轮询，所以事件只是提示：丢失一个事件只会让变化推迟到下一次轮询时显示，不会让变化被遗漏。

## 在服务端发布

在 `plugin.toml` 中添加 `live` 权限：

```toml
[server]
permissions = ["live"]
```

然后为某场比赛发布一个主题名：

```rust
use broccoli_server_sdk::prelude::*;

let host = Host::new();
host.live.publish(contest_id, "board", LiveAudience::Contest)?;
```

页面收到的主题为 `<plugin_id>.<name>`，对 ICPC 插件而言即 `icpc.board`。名称为 1 到 40 个字符，只能使用 `a-z`、`0-9`、`_` 和 `-`。受众（audience）决定谁能收到：

| 受众 | 收到者 |
| --- | --- |
| `LiveAudience::Contest` | 该比赛的所有页面 |
| `LiveAudience::Staff` | 仅比赛工作人员 |
| `LiveAudience::User { user_id }` | 仅该用户的页面 |

实时更新关闭时不会发送任何事件。同一台服务器每 250 毫秒最多发送一次相同的事件，而一连串发布中的最后一次总会发出，因此每次评测后连续发布只会产生少量事件，而不是每次一个。

### 每次出结果后

任何评测结果都可能改变的视图（例如榜单）可以在 `after_judging` 钩子中发布。在 `plugin.toml` 中声明钩子：

```toml
[[server.hooks]]
topic = "after_judging"
function = "announce_board"
mode = "notify"
```

并用 `announce_after_judging` 应答。提交属于某场比赛时，它会向整场比赛发布：

```rust
#[plugin_fn]
pub fn announce_board(input: String) -> FnResult<String> {
    Ok(Host::new().live.announce_after_judging(&input, "board")?)
}
```

如果视图在提交等待结果时也会显示它（例如榜单中的待定格子或提交动态），同样可以在 `after_submission` 钩子中用 `announce_after_submission` 发布。

## 在前端监听

`@broccoli/web-sdk/live` 中的 `useLiveTopic` 会在某个主题的每个事件到达时运行回调，并返回页面当前是否在接收事件。请把 `@broccoli/web-sdk/live` 加入前端的 `neverBundle` 列表，让插件与宿主共用同一条连接，而不是另开一条。

```tsx
import { liveBoardPace, SEAT_PACE } from '@broccoli/web-sdk/contest';
import { useLiveTopic } from '@broccoli/web-sdk/live';

const queryClient = useQueryClient();
const heard = useLiveTopic(
  contestId,
  'icpc.board',
  () => {
    void queryClient.invalidateQueries({ queryKey: ['icpc-standings', contestId] });
  },
  {
    spreadMs: SEAT_PACE.liveBoardPollMs,
    minIntervalMs: SEAT_PACE.liveBoardPollMs,
    minDelayMs: 2_500,
  },
);
// Poll only as a safety net while events arrive.
const pace = liveBoardPace(contest, live, serverNow(), SEAT_PACE, heard);
```

回调只在页面可见时运行，并分散在最多 `spreadMs`（默认 2 秒）内执行，避免满场选手在同一时刻读取同一变化。榜单这类每个选手在每次评测结果后都会读取的视图，应把读取分散到整个轮询周期内：比赛繁忙时，读取会像轮询一样均匀到达；分散时间太短，则每次出结果后所有座位会同时请求，拖慢所有人的服务器响应。`minIntervalMs` 限制回调的最高频率：期间到达的事件会合并到下一次运行。`minDelayMs` 是每次运行前的等待时间，声明了 `shared` 的路由需要它：等待时间应长于该路由的 `max_age_ms`，否则可能读到变化之前缓存的副本。转播密钥的读取是例外：服务器收到某个插件的事件时，会在任何页面收到该事件之前，丢弃该插件关于这场比赛、给转播密钥的共享应答，因此转播画面能立即读到变化（每 250 毫秒最多计算一次）。

对于不跟随榜单的视图，用 `livePace` 放慢轮询：

```ts
import { livePace } from '@broccoli/web-sdk/live';

const pace = livePace(heard, 30_000); // 300 seconds while heard, 30 otherwise
```

`useLiveRefresh(contestId, topic, queryKey, options)` 是简写形式，每个事件到达时都会使 `queryKey` 失效。
