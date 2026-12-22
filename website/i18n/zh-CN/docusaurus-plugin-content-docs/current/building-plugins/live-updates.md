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

然后为某场比赛发布一个主题名，或用 `publish_site` 向不属于任何比赛的站点页面（管理页或打印站页面）发布：

```rust
use broccoli_server_sdk::prelude::*;

let host = Host::new();
host.live.publish(contest_id, "board", LiveAudience::Contest)?;
host.live.publish_site(
    "stations",
    LiveAudience::Permission { permission: "print:manage".into() },
)?;
```

页面收到的主题为 `<plugin_id>.<name>`，对 ICPC 插件而言即 `icpc.board`。名称为 1 到 40 个字符，只能使用 `a-z`、`0-9`、`_` 和 `-`。受众（audience）决定谁能收到：

| 受众 | 收到者 |
| --- | --- |
| `LiveAudience::Contest` | 该比赛的所有页面；站点事件则为所有已登录的页面 |
| `LiveAudience::Staff` | 仅比赛工作人员 |
| `LiveAudience::User { user_id }` | 仅该用户的页面 |
| `LiveAudience::Permission { permission }` | 持有 `permission` 的查看者的页面 |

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

会变化的数据用 `@broccoli/web-sdk/live` 中的 `useLiveQuery` 读取。它接受 TanStack `useQuery` 的选项（`refetchInterval` 除外），另加刷新频率和监听位置。请把 `@broccoli/web-sdk/live` 加入前端的 `neverBundle` 列表，让插件与标签页共用同一条连接，而不是另开一条。

```tsx
import { liveBoardPace, SEAT_PACE } from '@broccoli/web-sdk/contest';
import { contestChannel, LiveIndicator, useLiveQuery } from '@broccoli/web-sdk/live';

const standings = useLiveQuery({
  queryKey: ['icpc-standings', contestId, page],
  queryFn: () => api.getStandings(contestId, page),
  // 标签页不在实时状态时的读取频率。
  pace: (board) => liveBoardPace(contest, board?.live ?? true, serverNow(), SEAT_PACE),
  live: {
    channel: contestChannel(contestId),
    topics: 'icpc.board',
    // 榜单的每一页，而不只是当前页。
    invalidates: ['icpc-standings', contestId],
    spreadMs: SEAT_PACE.liveBoardPollMs,
    minIntervalMs: SEAT_PACE.liveBoardPollMs,
    minDelayMs: 2_500,
  },
});

<LiveIndicator channel={contestChannel(contestId)} pollMs={5_000} />
```

查询会在其主题的每个事件到达时重新读取；标签页能收到事件时，只以十分之一的频率轮询作为保底（`livePace` 可设定其他慢速频率）。若刷新频率还要跟随随时间推移、没有事件通知的变化（例如比赛阶段），传入 `livePace: null` 保持原频率；频率函数的第二个参数表示频道当前是否实时。在同一主题上读取同一查询、且 `spreadMs`、`minIntervalMs` 和 `minDelayMs` 相同的多个视图共用一个订阅，因此一次变化只读取一次，无论有多少视图在显示它。事件流在连接中、不可用、被代理缓冲、被拒绝或已关闭时，按设定频率轮询。`subject` 按事件携带的 ID 过滤事件，例如只关心某一个提交。

不属于任何比赛的页面在 `SITE_CHANNEL` 上监听服务端用 `publish_site` 发布的主题。随时间而非随服务端可描述的事件变化的数据（例如队列长度、日志尾部）始终轮询：传入 `live: { pollOnly: '只轮询的原因' }`。

服务端分页表格（`DataTable`、`useServerTable`）用 `poll` 保持当前页最新：给出读取节奏，以及在哪里收到变化或为何只轮询。

```tsx
<DataTable
  queryKey={['print', 'jobs', contestId]}
  fetchFn={fetchJobs}
  poll={{
    everyMs: 10_000,
    live: {
      channel: SITE_CHANNEL,
      topics: 'print.jobs',
      // 表格的每一页。
      invalidates: ['print', 'jobs'],
      minIntervalMs: 10_000,
    },
  }}
/>
```

同一次变化的读取会分散在最多 `spreadMs`（默认 2 秒）内，并且只在页面可见时执行，避免全场选手在同一时刻读取同一变化。服务器重启后的 `reset` 也以同样方式分散。每个选手在每次出结果后都会读取的视图（例如榜单）应分散在整个轮询周期内：比赛繁忙时，读取会像轮询一样均匀到达；分散时间过短则会让所有座位在每次出结果后同时请求，拖慢所有人的服务器。`minIntervalMs` 限制读取频率：期间的事件会合并到下一次读取。`minDelayMs` 在每次读取前等待，声明为 `shared` 的路由需要它：等待时间应长于其 `max_age_ms`，否则可能读到变化之前缓存的副本。广播密钥的读取例外：服务器收到插件的事件时，会在任何页面收到事件之前，丢弃该插件针对该比赛缓存给广播密钥的共享应答，因此叠加层能立即读到变化（每 250 毫秒最多计算一次）。

`LiveIndicator` 显示频道状态：“实时”“连接中”“重新连接中”，或页面的刷新频率，悬停可查看原因。页面凡是显示更新状态的地方都应使用它。需要自行绘制的视图可用 `useLiveStatus(channel)` 获取同样的状态。

不属于查询的副作用可使用 `useLiveTopic(channel, topics, onChange, options)`：它在每个事件到达时运行 `onChange`，以同样方式分散和节流，并返回该频道当前是否实时。

## 告诉页面你改变了什么

当你的插件改变了 Web 应用显示的内容（例如揭示比赛的下一道题）时，用 `@broccoli/web-sdk/live` 的 `useAnnounceChange` 声明这一变更，所有显示它的查询都会重新读取。不要直接写 Web 应用自己的查询键。

```tsx
const announceChange = useAnnounceChange();
void announceChange('contest-problems', { contest: contestId });
```
