---
title: 实时更新
sidebar_label: 实时更新
sidebar_position: 8
---

# 实时更新

比赛页面会定时轮询。开启实时更新后，每个页面还会保持一条 `text/event-stream` 连接 `GET /api/v1/contests/{id}/events`，在页面显示的内容变化时收到通知。页面随即重新读取，轮询频率降为原来的十分之一。相关代码位于 `services::live_events`（发布与分发）和 `handlers::live`（事件流路由与开关）。

## 事件只是提示

`LiveEvent` 只包含主题、比赛和受众，不含其他内容：

| 主题 | 发布时机 | 受众 |
| --- | --- | --- |
| `clarifications` | 提问、回复、公告、切换公开状态或标记解决 | 公开的讨论为整场比赛，否则为工作人员、提问者和接收者 |
| `contest` | 比赛或其题目列表被修改 | 整场比赛 |
| `submission` | 比赛中某个提交出结果（`subject` 为提交 ID） | 提交者 |
| `<plugin_id>.<name>` | 插件调用 `live.publish`（ICPC 和 IOI 榜单在每次出结果后，以及 ICPC 揭榜时） | 由插件指定 |

页面收到事件后，会通过与轮询相同的路由、经过相同的可见性检查读取变化。因此事件流永远不会向查看者展示路由不允许其看到的内容，封榜期间的榜单也是如此。事件唯一可能携带的 ID 是 `subject`，而它本就是受众可以读取的。

所有实时视图都会继续以较慢的频率轮询，因此丢失事件（缓冲区已满、Redis 宕机、某条写入路径没有发布事件）只会让变化推迟到下一次轮询时显示，不会被遗漏。

## 跨服务器分发

`LiveEvents::publish` 把事件追加到一个 Redis 流 `<queue namespace>:live`，该流保留约 20,000 条记录。每台服务器从自己的游标读取该流（`live_events::run`），再通过广播通道把每条记录交给本机上打开的事件流，因此任何副本上的写入都会到达所有副本上的所有页面。Redis 记录 ID 即 SSE 的 `id`。

重新连接的页面会发送 `Last-Event-ID`，服务器最多补发 1,000 个错过的事件。如果这些事件已不存在（被裁剪，或 Redis 重启后为空），页面会收到 `ready {reset: true}` 并重新读取全部内容。某台服务器的读取落后或与 Redis 断开时，也会以同样方式向其事件流发送 `reset`。

同一台服务器在 250 毫秒内发出的相同事件会被合并，而一连串事件中的最后一个总会发出，因此每次评测后都发布的榜单事件，每一串只产生少量事件。

## 事件流

- 连接以 `ready` 开始，随后发送 `change`（`{topic, subject?}`，附带 `id`）和 `reset`。
- 空闲时每 15 秒发送一条注释，使代理保持连接。
- 打开连接所用的访问令牌过期时，以 `reauth` 结束；页面会在 2 秒内的随机时刻用新令牌重新连接。
- 管理员关闭实时更新时，以 `off` 结束。
- 查看者无权读取的比赛返回 404，页面不会再次请求。

响应带有 `Cache-Control: no-cache, no-transform` 和 `X-Accel-Buffering: no`，nginx 会据此对该响应执行 `proxy_buffering off`。压缩会跳过 `text/event-stream`。使用 nginx 时，`proxy_read_timeout` 应大于 15 秒（默认的 60 秒即可）。Cloudflare 隧道会直接透传事件流，不做缓冲。

## 开关

全新安装时实时更新处于关闭状态。拥有 `system:admin` 权限的用户可以在“系统状态”页面开启或关闭，或调用 `PUT /api/v1/admin/settings/live-updates {"on": true}`。该设置存放在 `platform_setting.live_updates` 中，对所有服务器生效：每台服务器每 5 秒重新读取一次。关闭期间不会发布任何事件，事件流路由返回 `503 LIVE_UPDATES_OFF` 并带有 `Retry-After: 600`，页面按原有频率轮询。关闭后，所有已打开的事件流会在 5 秒内结束。
