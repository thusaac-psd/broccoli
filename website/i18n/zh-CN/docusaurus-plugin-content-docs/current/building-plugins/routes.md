---
title: 路由
sidebar_label: 路由
sidebar_position: 2
---

# 路由

插件路由是服务器转发给插件某个导出函数的 HTTP 端点。你在 `plugin.toml` 中声明谁可以调用它，以及它的路径指向哪个比赛或题目。服务器在处理函数运行之前按照与自身比赛、题目端点相同的规则检查这两点，并把解析出的比赛交给处理函数。处理函数从不自行判断比赛是否可见或是否正在进行。

路由挂载在 `/api/v1/p/<plugin-id>` 之下，后接路由的 `path`。

## 声明路由

```toml
[[server.routes]]
method = "GET"
path = "/api/plugins/ioi/contests/{contest_id}/problems/{problem_id}/submission-status"
handler = "api_submission_status"
access = "participant"
contest = "{contest_id}"
problem = "{problem_id}"
contest_type = "ioi"
```

| 键 | 含义 |
| --- | --- |
| `method`、`path`、`handler` | HTTP 方法、路径模式以及响应它的导出函数。 |
| `access` | 谁可以调用该路由：`public`、`user`（默认）、`participant`、`spectator` 或 `broadcast`。 |
| `permission` | 调用者必须持有的权限，例如 `contest:manage`。 |
| `contest` | 指明路由所操作比赛的路径参数，写法与 `path` 中一致。 |
| `problem` | 指明题目的路径参数：路由声明了 `contest` 时为该比赛中的题目，否则为独立题目。 |
| `contest_type` | 路由唯一服务的比赛类型。需要同时声明 `contest`。 |
| `scopes` | `broadcast` 路由接受的转播密钥用途，例如 `["director"]`。 |
| `limits` | `broadcast` 路由的 `max_body_bytes`（最多 1 MiB）和 `per_second`，即一把密钥每秒最多发送的请求数（最多 100）。 |

如果清单中这些键的组合是服务器无法执行的，插件不会加载，`broccoli-dev plugin build` 也会报告错误：`public` 路由指定了比赛、题目或权限，`participant` 未声明 `contest`，`spectator` 路由不是 `GET`、未声明比赛，或声明了题目或权限，`broadcast` 路由未声明比赛、声明了题目或权限，或缺少 `scopes` 或 `limits`，其他路由声明了 `scopes` 或 `limits`，`contest_type` 未声明 `contest`，参数不在 `path` 中，或出现未知的键。同一 `method` 和 `path` 声明两次的清单同样不会加载，因此路由的访问规则永远不会被后面的声明替换。

## 谁可以调用

| `access` | 调用者 |
| --- | --- |
| `public` | 任何人，无论是否登录。用于自行认证调用者的路由，例如打印插件的打印站端点。 |
| `user` | 已登录的用户。 |
| `participant` | 已在路由所属比赛中报名的已登录用户，或持有 `contest:manage` 的用户。 |
| `spectator` | 与 `user` 一样可以读取路由所属比赛的任何人；在组织者公开了该比赛的榜单时，还包括其他任何人，无论是否登录。持有该比赛转播密钥的调用者无论榜单是否公开都可以读取。只能用于声明了比赛、未声明题目或权限的 `GET` 路由。 |
| `broadcast` | 只有持有该比赛转播密钥、且密钥用途在 `scopes` 中的调用者，其他任何人都不行，无论是否登录。可以是任何方法。只能用于声明了比赛、未声明题目或权限，并声明了 `limits` 的路由。 |

访问令牌无效、过期或已失效时，所有路由（包括 `public` 路由）都返回 `401`，以便网页客户端刷新令牌。用户的角色、密码或账号在令牌签发后发生变化，该令牌即失效。因此处理函数在 `req.auth` 中看到的始终是调用者当前的权限。

### 旁观者

`spectator` 路由用于向无法以其他方式读取比赛的人展示比赛结果，例如组织者在现场赛分发的公开榜单。组织者在比赛设置中通过**公开榜单**（`public_results`）逐场开启，网页应用会在 `/public/contests/<id>/ranking` 为任何人（无论是否登录）展示该比赛的 `ranking.content` 插槽。该设置关闭时，或比赛尚未激活、已经停用时，无法读取该比赛的调用者得到的 `404` 与读取其他无权读取的比赛时相同。

服务器为旁观者解析比赛的方式与其他调用者相同，`participant` 为 `false`，阶段为比赛自身的阶段；调用者未登录时没有 `auth`。处理函数向他们展示什么由你决定，与对待既非参赛者也非工作人员的已登录用户完全一样：比赛期间隐藏或临近结束时封榜的榜单，对旁观者同样隐藏或封榜。只在你愿意向任何能读取该比赛的人展示其答复的路由上声明 `spectator`，绝不要用于读取比赛题目的路由。

转播密钥是组织者为某一场比赛的转播生成的密钥：转播画面通过 `X-Broadcast-Key` 请求头发送它，无论比赛榜单是否公开，都能读取该比赛的旁观者路由，而不能读取其他任何路由。处理函数看到的这类调用者是没有 `auth` 的旁观者，`contest.broadcast` 是密钥的用途：为播出画面创建的密钥是 `"overlay"`，为主持人和解说创建的是 `"desk"`（没有密钥时该字段不存在）。两种密钥都请展示榜单公开时你向旁观者展示的内容。叠加画面的密钥会出现在每个播出源的地址里，所以只给主持人看的内容（例如他们的备注）请只提供给 `"desk"` 密钥。服务器从不转发密钥本身；携带密钥的插件请求即使同时带有用户令牌也没有 `auth`，因此组织者预览转播画面时看到的就是播出的内容。该密钥也能打开比赛的实时事件流，收到发布给整场比赛的每条[实时更新](./live-updates.md)，因此你发布变化后，转播画面会立即重新读取你的路由。

```toml
[[server.routes]]
method = "GET"
path = "/api/plugins/icpc/contests/{contest_id}/standings"
handler = "api_standings"
access = "spectator"
contest = "{contest_id}"
contest_type = "icpc"
```


### 发送内容的程序

除 `broadcast` 路由外，转播密钥只能读取。持有密钥的程序通过 `broadcast` 路由向插件发送内容，例如推荐下一个镜头的导播程序。处理函数运行前，服务器会先检查路由的规则：

- 只有该比赛的、用途在 `scopes` 中的密钥能调用它，方法不限。不带密钥的请求得到 `401`，即使同时带有组织者的令牌也是如此；其他用途的密钥得到 `403`；其他比赛的密钥得到 `404`。密钥只从请求头读取，绝不从查询参数读取。
- 请求体超过 `limits.max_body_bytes` 得到 `413`。同一把密钥一秒内超过 `limits.per_second` 次请求得到 `429`，按所有服务器合计。
- 吊销的密钥在下一次请求时即失效。

处理函数看到的调用者与旁观者路由上相同：没有 `auth`，并带有 `contest.broadcast`。请求体仍要校验：密钥的持有者是程序，密钥一旦泄露，持有者可以向这一场比赛发送你的路由接受的任何内容。让 `broadcast` 路由能改变的内容只限于其密钥用途所需。

```toml
[[server.routes]]
method = "POST"
path = "/api/plugins/studio/contests/{contest_id}/suggestions"
handler = "api_post_suggestions"
access = "broadcast"
contest = "{contest_id}"
scopes = ["director"]
limits = { max_body_bytes = 8192, per_second = 10 }
```

## 服务器检查的内容

以下情况在处理函数运行之前由服务器作答，与服务器针对同一资源的自身端点完全一致：

| 状态码 | 错误码 | 情形 |
| --- | --- | --- |
| `400` | `VALIDATION_ERROR` | 声明的 `contest` 或 `problem` 参数不是 ID，或路由声明了尚未开始的比赛中的题目（无论题目是否在比赛中都如此回答；持有 `contest:manage` 的用户可以提前读取）。 |
| `401` | `TOKEN_MISSING`、`TOKEN_INVALID` | 需要令牌的路由未携带令牌，或令牌无效、已失效。 |
| `403` | `PERMISSION_DENIED` | 调用者缺少 `permission`，或在 `participant` 路由上不是公开比赛的参赛者。 |
| `404` | `NOT_FOUND` | 调用者无法读取该比赛或题目、资源不存在、题目不属于该比赛，或比赛属于其他 `contest_type`。 |
| `503` | `PLUGIN_DISABLED` | 你的插件，或决定谁可以读取该路由题目的插件，已被禁用。带 30 秒的 `Retry-After`：管理员重新启用后即恢复服务。 |
| `503` | `PLUGIN_UNAVAILABLE` | 决定谁可以读取该路由题目的插件当前无法答复。带有 `Retry-After`。 |

比赛类型插件被禁用或未加载时，服务器保持其比赛可读，并以 `plugin_outage` 标记。该插件管辖的题目和提交仍会列出，其插件管辖的字段为 `null`，并由 `withheld` 字段说明原因；整个答复都取决于该插件的读取会返回上表中的某个 `503`。在其比赛之外，属于这些比赛的题目在插件无法作答期间，只有其可见性查询声明在那里裁决的种类才会被扣留；若你的插件在比赛开放之前对题库隐藏题目，请声明它们：

```toml
[[server.queries]]
topic = "visibility"
function = "decide_visibility"
outside_contest = ["problem", "sample", "attachment"]
```

种类为 `problem`、`sample`、`attachment` 和 `submission`。未声明的种类在那里遵循宿主的规则。

用 `decides` 声明你的可见性查询究竟判断哪些种类。宿主从不就其他种类的资源询问它，这些资源只遵循宿主的规则。只隐藏提交结果的插件这样声明：

```toml
[[server.queries]]
topic = "visibility"
function = "decide_visibility"
decides = ["submission"]
```

可选种类为 `outside_contest` 的种类加上 `contest` 和 `clarification`。不声明 `decides` 时，你的查询会被问到每一种类，宿主因此要通过你的插件为每位查看者判断比赛页面和答疑，无法让多位查看者共用一次读取。

可见性查询从不会被问到管理人员（`contest:manage` 或 `submission:view_all`），他们看到的是主机规则所显示的内容。向管理人员展示比参赛者更多内容的路由也以同样的方式判断管理人员：后端用 `req.is_staff()`，插件前端用 `@broccoli/web-sdk/permissions` 中的 `isStaff`。

在宿主能看到的内容都没有变化时，宿主会在最多 3 秒内复用你的可见性查询对同一查询的答复。宿主能看到的内容包括：提交的行、其比赛和阶段、查看者的报名、你的插件配置、你的某个路由接受的写入（`GET` 以外的任何方法，且答复成功），以及你的插件运行过的定时器。路由写入或定时器会在其运行的服务器上立即使你此前的答复失效；其他服务器在 3 秒内体现该变化。你的插件从其他地方（评测回调、钩子）进行的写入在所有服务器上都在 3 秒内体现；对于已经答复过的资源，插件内部时钟把决策从显示变为隐藏的情况也是如此。你的查询未能及时答复时，它管辖的内容被暂扣；它过去一分钟内对同一查询的上一次答复只会隐藏更多，绝不会显示更多，也绝不会把故障变成“未找到”。

未激活或已停用的比赛仅对 `contest:manage` 可见。私有比赛对其参赛者和 `contest:manage` 可见。

## 处理函数收到的内容

对于声明了 `contest` 的路由，`req.contest()` 是解析出的比赛；对于声明了 `problem` 的路由，`req.problem_id()` 是对应的题目：

```rust
fn handle_submission_status(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let user_id = req.require_user_id()?;
    let contest = req.contest()?;
    let problem_id = req.problem_id()?;
    if contest.phase != ContestPhase::Running {
        return Err(PluginHttpResponse::refuse(
            409,
            Refusal::ContestNotRunning,
            "The contest is not running",
        )
        .into());
    }
    // ...
}
```

`RouteContest` 包含 `id`、`contest_type`、`is_public`、`participant`（调用者是否已报名）和 `phase`。`phase` 是服务器的 `ContestPhase`：`Unactivated`、`Upcoming`、`Running`、`Ended` 或 `Deactivated`。直接与其比较，或使用 `has_started()`、`has_ended()` 以及供排行榜使用的 `stage()`（返回 `ContestStage`：`Before`、`During` 或 `After`）。不要在自己的 SQL 中根据 `start_time` 和 `end_time` 计算阶段。

`phase` 是整场比赛的阶段。它会保持 `Running`，直到最后一位选手结束（延后开始、延长了时间或被单独暂停的选手），因此按时开始的选手可能已过了自己的结束时间，而阶段仍在进行中。选手为自己执行的操作（使用令牌、领取某样东西）还要像宿主检查提交那样按他自己的计时把关：`contest::participant_clock(host, contest_id, user_id)?.may_act()` 在他自己的时间窗口内、且比赛和他本人都未暂停时为真。

在未声明 `contest` 的路由上调用 `req.contest()` 属于插件缺陷，请求会以内部错误失败。

其他路径参数（例如对局 ID 或提交 ID）由插件自行通过 `req.param::<T>("name")` 读取。缺失或无法解析的值返回 `400 INVALID_PATH_PARAMETER`。

## 共享开销大的读取

对于同一类观看者答案都相同的 `GET` 路由（例如记分板），可以声明 `shared`。服务器会为每一类观看者只计算一次答案，并带 `ETag` 把它提供给这一类的所有人，直到答案超过 `max_age_ms`（至多 60 000）或任意插件配置发生变化。已持有该答案的客户端会收到不带响应体的 `304`；Web SDK 的 `api.get` 会替你发送 `If-None-Match`。

```toml
[[server.routes]]
method = "GET"
path = "/api/plugins/icpc/contests/{contest_id}/standings"
contest = "{contest_id}"
handler = "api_standings"
shared = { max_age_ms = 2000 }
```

共享读取的处理函数永远不知道是谁在请求：它收到的请求没有 `auth`、没有请求头、也没有请求体，而是由 `req.viewer` 说明这一类观看者：是否已登录，以及持有哪些权限。`req.contest()` 仍然说明他们是否已报名（`participant`）。此时 `req.is_shared()` 为真，`req.user_id()` 为 `None`，`req.is_signed_in()`、`req.is_staff()` 和 `req.has_permission()` 按这一类回答。服务器以这个请求作为答案的键，因此只有当处理函数无法区分两位观看者时，他们才会共享同一个答案，一位观看者的视图永远不会提供给另一位。

共享读取只能看到它声明的查询参数，至多 8 个；客户端附加的其他参数永远不会到达处理函数，因此 `?_=1`、`?_=2` 等共享同一个答案。路径中的比赛和题目 ID 以服务器解析出的 ID 到达处理函数，因此 `/contests/007/...` 和 `/contests/7/...` 也是同一个请求。

```toml
shared = { max_age_ms = 2000, query = ["page"] }
```

当答案确实取决于请求者时（例如私有记分板上参赛者自己的那一行），返回 `PluginHttpResponse::per_viewer()`，服务器会用该请求者的完整请求再调用一次处理函数，不共享：

```rust
if req.is_shared() && board_is_private && req.is_signed_in() && !req.is_staff() {
    return Ok(PluginHttpResponse::per_viewer());
}
```

共享答案反映的是计算时插件数据的状态，因此观看者看到的内容至多晚 `max_age_ms`。请选择页面能接受的最长延迟。你的路由接受的一次写入（例如组织者公布冻结的记分板）会让接收它的服务器立即重新计算你的共享答案；其他服务器在 `max_age_ms` 内跟上。你的插件就某场比赛发布的[实时更新](./live-updates.md)也会让各服务器在收到该事件时，重新计算你关于这场比赛、给转播密钥的共享答案，因此转播画面在收到事件后重新读取即可看到变化。其他观看者仍使用 `max_age_ms` 内的副本。

当服务器忙到无法及时计算共享答案（处理函数超过截止时间，或数据库繁忙或不可达）时，只要该观看者类别最近一次计算出的答案不超过 `max_age_ms` 加 30 秒（从其计算开始时算起），服务器就返回这份答案，而不是 `503 PLUGIN_UNAVAILABLE`，即使其后的写入已使它过时。这样的答案带有 `x-broccoli-stale` 响应头，值为答案的年龄（秒）。它从不跨越配置变更：被设为私有的记分板会立即停止提供。处理函数因其他原因失败时（返回错误、答案格式错误、插件未加载或正在关闭），运行它的请求收到该错误；等待这次计算的其他观看者收到 `503 PLUGIN_UNAVAILABLE` 并重试。拒绝或按观看者区分的答案从不作为过时答案返回。

该响应头只标记这种回退。答案超过 `max_age_ms` 但仍是当前的（其后没有写入）时，在计算其后继答案期间，服务器会在其年龄之后最多 30 秒内照常返回它，不带该响应头。

每台服务器各自保存答案，因此在多台服务器的部署中，当某台服务器过忙时，观看者从它那里得到的答案可能比另一台已经展示过的更旧，最长 `max_age_ms` 加 30 秒。

## 分页提供长列表

如果路由的答案中有一个可能很长的列表（例如记分板的各行），可以声明 `list`。处理函数仍然计算整个列表（路由同时声明了 `shared` 时，每一类观看者只计算一次），服务器再把其中一页提供给每位请求者：

```toml
list = { field = "rows", key = "user_id", search = ["username", "display_name"] }
```

`field` 指明答案中按顺序存放各行的数组。服务器读取以下四个查询参数，它们不会到达处理函数：

- `page`（从 1 开始）和 `per_page`（默认 50，至多 200）选定页面。
- `search` 只保留 `search` 所列字段中包含该文本的行，不区分大小写。
- `pin` 通过 `key` 字段指定一行。无论请求哪一页、搜索什么，服务器都会返回这一行，因此观看者在任何一页都能看到自己的排名。

答案是处理函数返回的对象，其中 `field` 只含这一页，并加上 `pagination`（`page`、`per_page`、与搜索匹配的总行数 `total`、`total_pages`）、`pinned`（指定的行，或 `null`）以及 `list_version`。整个列表一变，`list_version` 就跟着变：逐页读取全部数据的客户端（例如导出 CSV）应检查每一页的 `list_version` 是否相同，若有不同，就从第一页重新读取。各行保留处理函数给出的字段，因此处理函数在整个列表上算出的名次在每一页、每次搜索中都保持正确。声明了 `shared` 的路由不能再在 `query` 中声明这些参数。

## 为前端生成返回类型

处理函数返回 `Answer<T>` 时，以 200 状态返回以 `T` 为内容的 JSON，返回什么也写在函数签名里。`testing::Contract` 根据这些签名生成 `frontend/src/contract.gen.ts`，其中包含路由返回和读取的每个类型，以及说明每条路由返回什么的 `Routes` 接口。这样，在 Rust 中改了字段名，前端的类型检查就会失败，而不会在运行时读到 `undefined`。

只为测试启用生成器，WASM 模块就不会带上它：

```toml
[dev-dependencies]
broccoli-server-sdk = { version = "0.2", features = ["guest", "typescript"] }
ts-rs = "12.0.1"
```

为这些类型派生 `TS`，并列出 `plugin.toml` 中的每条路由及其处理函数：

```rust
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Status {
    pub enabled: bool,
    pub wait_seconds: Option<u32>,
}

pub fn handle_status(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<Status>, ApiError> {
    // ...
}

#[test]
fn the_frontend_contract_is_current() {
    broccoli_server_sdk::testing::Contract::new()
        .route("api_status", handle_status)
        .route_with_body("api_reset", handle_reset)
        .limit("MAX_REASON_CHARS", MAX_REASON_CHARS)
        .check();
}
```

`Created<T>` 则以 201 状态返回。读取请求体的处理函数，第三个参数是请求体，由导出函数用 `parse_body(req, code)` 解析：缺少或格式错误的请求体会以 400 状态和你自己的拒绝代码拒绝。前端不调用的路由用 `not_for_the_frontend` 列出；只用于查询参数的类型用 `query_value` 添加。缺少路由或文件过期时，测试会失败。设置 `WRITE_PLUGIN_CONTRACT=1` 运行该测试即可写入文件，然后提交它。

声明了 `shared` 的路由可以返回 `SharedAnswer<T>`：`Everyone(answer)`，或用 `PerViewer` 代替 `PluginHttpResponse::per_viewer()`。如果 `shared` 还声明了 `list`，生成的返回类型会包含服务器添加的分页字段。

带有 `skip_serializing_if` 的字段还需要 `#[cfg_attr(test, ts(optional))]`，这样生成的字段才会标记为可能缺失。

前端用 `usePluginRoutes` 调用路由，它会检查路径、路径参数和请求体，并给出返回值的类型：

```tsx
import { usePluginRoutes } from '@broccoli/web-sdk/api';

import { LIMITS, type Routes } from './contract.gen';

const routes = usePluginRoutes<Routes>('my-plugin');
const status = await routes.get(
  '/api/plugins/my-plugin/contests/{contest_id}/status',
  { path: { contest_id: contestId } },
);
```

`routes.post` 会附带幂等键，因此响应丢失后重试不会重复执行。`routes.send('PUT', path, options)` 只发送一次请求，不带幂等键，并直接返回结果，适合重复执行也无害的请求，例如多数 PUT 和 DELETE 路由。

## 错误

处理函数返回 `Result<PluginHttpResponse, ApiError>`，而 `ApiError` 只有两种：

- 客户端错误，通过 `PluginHttpResponse::refuse(status, code, message)` 构造。其响应体采用服务器的错误格式 `{"code": ..., "message": ...}`。`code` 是插件的拒绝码之一，用 `refusal_codes!` 统一声明（见下文），`message` 是写入日志的英文说明。
- 内部错误：`?` 转换的所有 `SdkError`（例如查询失败），以及通过 `ApiError::internal(detail)` 包装的任何内容。详情写入服务器日志，调用者收到带通用消息的 `500 INTERNAL_ERROR`，永远不会看到详情。

服务器以插件 ID 为前缀转发客户端错误：`cooldown` 插件的 `COOLDOWN_ACTIVE` 到达调用者时是 `cooldown.COOLDOWN_ACTIVE`，其文本来自翻译包中的 `cooldown.apiError.COOLDOWN_ACTIVE`（见[翻译](./translations.md)）。因此插件的错误码永远不会被当作服务器自己的错误码，例如 Web 客户端会据以行动的 `TOKEN_INVALID` 或 `PLUGIN_UNAVAILABLE`。客户端错误只以 `400`、`403`、`404`、`409`、`413` 或 `429` 发出；其他客户端错误状态码一律以 `400` 发出。调用者是否已登录由服务器判断：请在清单中声明 `access`，而不是返回 `401`。在 `public` 路由上，`req.require_user_id()` 对匿名调用者返回 `403 SIGN_IN_REQUIRED`。

把路由和钩子用到的每个拒绝码声明在一个枚举中，并用一个测试确保每个拒绝码在每个翻译包中都有文本，这样任何拒绝都不会以含义不符的通用提示出现在用户面前：

```rust
broccoli_server_sdk::refusal_codes! {
    pub enum Refusal {
        /// A token is spent while the contest is not running.
        ContestNotRunning = "CONTEST_NOT_RUNNING",
    }
}

#[test]
fn every_refusal_code_has_a_text_in_every_pack() {
    broccoli_server_sdk::testing::assert_refusal_codes_translated::<Refusal>();
}
```

该测试读取插件的 `plugin.toml` 及其声明的翻译包，并同时检查 SDK 自己对路由作出的拒绝码（`INVALID_PATH_PARAMETER`、`SIGN_IN_REQUIRED`）。

拒绝可以用 `.detail(name, value)` 给出它所涉及的数字，该方法只接受数字和词语。客户端把每一项作为参数传给该代码的文本，这样翻译包中的文本就能说明限制是多少：

```rust
PluginHttpResponse::refuse(413, Refusal::TooManyPages, "too long")
    .detail("pages", pages)
    .detail("limit", max_pages)
```

```toml
'print.apiError.TOO_MANY_PAGES' = '该文档共 {pages} 页，本场比赛每份最多打印 {limit} 页。'
```

插件路由返回的任何 `5xx` 都由服务器自己作答，因此即使处理函数手工构造了 `500` 响应，数据库或宿主的文本也不会出现在响应体中。既不是成功也不是客户端错误的状态码（例如重定向）同样如此处理。

响应只有状态码和 JSON 响应体：所有响应头都由服务器自己写入。响应体总是以 `application/json` 发送，并带有 `X-Content-Type-Options: nosniff` 和不允许运行任何内容的 `Content-Security-Policy`，因此路由永远无法在服务器的源上设置 Cookie、重定向或提供页面。

对于调用者无权查看的资源，返回与不存在的资源相同的 `404`，使路由不会向调用者透露哪些 ID 已被使用。

## 读取比赛结果

排行榜或比赛结果的其他视图通过 SDK 的比赛辅助函数读取结果，因此每个插件都按同样的规则读取：

- `contest::problems(host, contest_id)` 按比赛的顺序给出比赛的题目，以及比赛给每道题目的标签。请用这些标签命名排行榜的各列，与宿主自己的比赛页面一致。
- `contest::standing_result("s")` 是提交行 `s` 持有已确定结果的 SQL 条件。宿主把仍可能改变的结果（评测中的结果，或重试仍可能收回的系统错误）保持在非终态，因此只读取已确定结果的排行榜，不会在提交重新评测期间把某格降为 0。
- `contest::results_may_change(host, contest_id, phase)` 说明排行榜是否仍可能改变：比赛进行中，或仍有提交在评测。请把它作为排行榜的 `live` 返回，Web SDK 的 `liveBoardPace` 会据此安排排行榜的刷新节奏。
- `visibility::hide_outcome()` 是向查看者隐藏提交全部结果的可见性决定，与封榜或不显示任何信息的反馈级别一样。此后每个客户端都把该提交读作已隐藏，而不会读作已评测却没有结果。
- 改变查看者能看到提交哪些内容的插件操作（例如解锁隐藏结果的令牌），在完成后调用 Web SDK 的 `announceSubmissionVisibilityChange(submissionId)`。宿主随后在应用的每个已打开标签页中重新读取该提交的每个视图，包括因结果被隐藏而停止刷新的视图。插件自己的查询若其结果取决于查看者能看到的内容（令牌数量、得分明细、按令牌提交计分的排行榜），其查询键取自 `submissionViewKeys.plugin(pluginId, ...)`，宿主会一并重新读取。请根据你的路由给出的信息决定为哪些提交提供此类操作，而不要根据提交的状态：查看者读到的可能是已隐藏的状态。

## 查询比赛结果是否封存

只在比赛结果公开时才展示内容的路由（直播的实时画面、首次通过的推送）声明
`results_held`，请求里的比赛信息就会说明此刻结果是否封存：

```toml
[[server.routes]]
method = "GET"
path = "/contests/{contest_id}/feed"
contest = "{contest_id}"
results_held = true
handler = "feed"
```

```rust
let held = req.contest.as_ref().and_then(|c| c.results_held);
if !held.is_some_and(|h| h.is_open()) {
    // 封存中或无法确定：不要展示任何会泄露封存结果的内容。
}
```

取值为 `held`、`open` 或 `unknown`。把 `unknown` 当作 `held` 处理：它表示比赛类型
没有声明规则，或者它的回答出错、超时。主机只为声明了 `results_held` 的路由查询，
不需要的路由不付出任何代价。`results_held` 路由必须指明比赛，且不能是 `shared`，
因为它的回答只在读取的那一刻成立。

同一请求的 `contest.results_hold` 是得出该取值的规则（见下文），取值为 `unknown`
时不提供。要说明结果何时会被封存、而不只是此刻是否封存，就读取它：规则为
`until_end` 的比赛在开始前读到 `open`，但整场比赛都会封存结果。

### 声明比赛类型的规则

比赛类型通过回答 `results_hold` 查询来说明如何封存结果，回答的是一条规则，而不是
是或否。主机在每个请求中根据规则、比赛当前的时长和比赛时钟算出取值，所以封存一到
时间，下一个请求就会读到封存，与主机缓存了什么无关：

```toml
[[server.queries]]
topic = "results_hold"
function = "results_hold"
```

```rust
use broccoli_server_sdk::types::{ResultsHold, ResultsHoldQuery, hold_minutes};

#[plugin_fn]
pub fn results_hold(input: String) -> FnResult<String> {
    let ResultsHoldQuery { contest_id } = serde_json::from_str(&input)?;
    let host = Host::new();
    let duration_ms = contest::clock(&host, contest_id)?.clock.duration_ms();
    let rule = ResultsHold::LastMinutes {
        minutes: hold_minutes(saved_minutes(&host, contest_id)?, duration_ms),
        revealed: revealed(&host, contest_id)?,
        opened_ms: None,
    };
    Ok(serde_json::to_string(&rule)?)
}
```

规则如下：

| 规则 | 开始前 | 进行中 | 结束后 |
| --- | --- | --- | --- |
| `never` | 公开 | 公开 | 公开 |
| `always` | 封存 | 封存 | 封存 |
| `until_end` | 公开 | 封存 | 公开 |
| `last_minutes` | 公开 | 结束前 `minutes` 分钟起封存 | 封存，直到 `revealed` |

已经开始的 `last_minutes` 封存不会撤回：把它开始时的比赛时间填入 `opened_ms`，
封存期间比赛结束时间推后，只会让封存变长，而不会公开已封存的内容。
`hold_minutes` 和 `hold_from_ms` 给出的分钟数和起点与主机相同，按规则封榜的榜单
与它精确到毫秒一致。

查询需在 200 毫秒内回答，否则路由读到 `unknown`。主机最多缓存一场比赛的规则
10 秒，失败的回答缓存 2 秒。规则读取的、存在插件自己存储里的内容变化时（例如揭晓），
调用 `host.live.hold_changed(contest_id)`（需要 `live` 权限）：每台服务器都会丢弃缓存的
规则并重新查询。主机在每个请求中读取比赛的时间和暂停，并在比赛被修改、比赛的插件设置
（或插件全局设置）保存时自行丢弃规则，这些情况都无需调用。

## 提供可被其他插件找到的数据源

路由可以为比赛提供某一类数据源，其他插件不必写出你的插件名就能读取，例如直播场地图要用的配送数据。在路由旁声明：

```toml
[[server.routes]]
method = "GET"
path = "/api/plugins/my-plugin/contests/{contest_id}/deliveries"
handler = "api_deliveries"
access = "spectator"
contest = "{contest_id}"

[[server.feeds]]
kind = "deliveries"
route = "/api/plugins/my-plugin/contests/{contest_id}/deliveries"
label = "my-plugin.feed.deliveries"
```

- `kind` 只能由小写字母、数字和连字符组成。它的名字和返回结构，要与读取它的插件约定好。
- `route` 必须是你的某个指向比赛的 `GET` 路由，否则插件加载失败。
- `label` 是你自己翻译文件中的键，读取方用它显示数据源的名称。

读取方调用 `GET /api/v1/contests/{id}/feeds?kind=deliveries`（`listContestFeeds`），得到服务器上已加载、声明了这一类数据源的所有插件：插件 ID、填好比赛的路由，以及名称的键。能看这场比赛榜单的人都可以调用：持有该比赛直播密钥的程序、比赛公开结果期间的任何人，以及能查看该比赛的已登录用户。路由本身的访问规则不变，这个列表只说明数据源在哪里。比赛没有启用你的插件时，路由应明确说明，例如返回 `404`。

## 把提交放到比赛时钟上

组织者可以暂停进行中的比赛。比赛暂停期间，比赛时钟停止走动，因此比赛的结束时间、封榜以及每个提交的已用时间都会顺延暂停的时长。不要自己减去 `start_time`，请通过 SDK 读取比赛时间：

- `contest::clock(host, contest_id)` 用一条语句读取比赛时钟和数据库时钟的当前时间。其 `now_elapsed_ms()` 是当前的比赛时间，`clock.elapsed_ms(t)` 是时刻 `t` 的比赛时间，`clock.duration_ms()` 是比赛时长，`wall_ms(t)` 是比赛时间到达 `t` 的时刻（即封榜在挂钟上的开始时刻），`clock.end_at_ms(now)` 是比赛的结束时刻。
- `contest::instant_ms_sql("s.created_at")` 是某个时刻的纪元毫秒数，取整方式与时钟相同。
- `contest::elapsed_ms_sql("c", "s.created_at")` 是提交的比赛时间（毫秒）的 SQL 表达式，已扣除此前的暂停。
- `contest::participant_elapsed_ms_sql("c", "cu", "s.created_at")` 是同一时间在选手自己计时上的值，读取他的报名记录 `cu`（`LEFT JOIN contest_user cu ON cu.contest_id = s.contest_id AND cu.user_id = s.user_id`）：组织者可以给选手延后开始、延长时间或单独暂停，其时间从他自己的开始时间算起，扣除他开始之后的暂停（整场的和他自己的）。延长时间只推迟结束时间，不改变比赛时间。
- `contest::end_ms_sql("c", "NOW()")` 是比赛结束时刻（纪元毫秒）的 SQL 表达式，已顺延至今为止的每次暂停。凡是在比赛结束时关闭的东西，都与它比较。
- `contest::participant_clock(host, contest_id, user_id)` 是某位选手从自己的开始到自己的结束的时钟。`contest::participant_times(host, contest_id)` 读取所有单独调整过时间的选手各自的时间（`ParticipantTime`），`clock.for_participant(&time)` 把比赛时钟换成其中一位的时钟。
- `time.settled_elapsed_ms()` 是此刻所有选手自己的计时都已经过的比赛时间。按比赛时间排名、而单独调整过时间的选手仍可能超过的结果（一血），要等到它不晚于这个时间才显示。
- `contest::closes_ms_sql("c", "NOW()")` 和 `time.closes_at_ms()` 是比赛对最后一位选手结束的时刻：`end_ms_sql` 再加上选手超出它的最长时间，以及仍在进行的单独暂停。凡是在还有人比赛时保持开放的东西，都与它比较。

凡是放在选手时间上的东西（罚时、解题时间、比较先后、封榜划分），都放在选手自己的时钟上。

排行榜会读取比赛的全部提交。在排行榜上，用 `instant_ms_sql` 选取时刻，只读取一次时钟和 `participant_times`，再在 Rust 中把每一行放到其选手的时钟上换算。`elapsed_ms_sql` 在每一行上都要读取比赛的暂停记录，暂停之后排行榜的开销会成倍增加。比赛时间不会倒退，所以在同一名选手的提交之内，对时刻做聚合得到的结果相同：取 `MIN(created_ms)` 再换算，并按时刻排序。跨选手比较时，要按各自的已用时间排序，而不是按时刻：延后开始的选手可能在挂钟上更晚、在自己的时钟上却更早地通过，所以一血和同分时的先后都按已用时间判定。只涉及少量行的查询仍可使用这些 SQL 表达式。

它们都遵循同一条规则 `broccoli_server_sdk::types::ContestClock`，宿主自己的提交窗口也使用它，因此插件与宿主的结果精确到毫秒一致。插件若自己读取比赛原始的 `start_time` 或 `end_time`，仓库检查 `contest_clock` 会报错。

```rust
let sql = format!(
    "SELECT s.user_id, {at} AS created_ms FROM submission s \
     WHERE s.contest_id = {id} ORDER BY s.created_at, s.id",
    at = contest::instant_ms_sql("s.created_at"),
    id = p.bind(contest_id),
);
let rows: Vec<Row> = host.db.query_with_args(&sql, &p.into_args())?;
let time = contest::clock(host, contest_id)?;
let own_times = contest::participant_times(host, contest_id)?;
for row in &rows {
    let own = own_times
        .get(&row.user_id)
        .map_or(time.clock.clone(), |t| time.clock.for_participant(t));
    let elapsed_ms = own.elapsed_ms(row.created_ms);
    // 按 elapsed_ms 排名
}
let frozen_from_ms = time.clock.duration_ms() - freeze_minutes * 60_000;
let frozen = time.now_elapsed_ms() >= frozen_from_ms;
```

### 自行计时的比赛类型

比赛类型自己的计时（对局截止时间、按计划开始的阶段）若不跟随比赛时钟，这种类型的比赛就不能暂停：暂停会停止提交，而它的计时仍在继续。宿主会以 `409 CONTEST_CLOCK_UNSUPPORTED` 拒绝暂停此类比赛。若你的类型所计的每个时间都来自 SDK，请声明它跟随比赛时钟：

```rust
host.registry.register_contest_type_with_options(
    "my-type",
    "my_submit",
    "my_code_run",
    ContestTypeOptions {
        follows_contest_clock: true,
        ..ContestTypeOptions::default()
    },
)?;
```

`register_contest_type` 不作此声明，用它注册的类型不能暂停。

### 只判通过与否的比赛类型

比赛类型若只判定每次提交通过与否、不计分，请在同一组选项中声明 `pass_fail: true`。宿主的页面随后只显示其提交的结果，不在旁边显示分数，因为 1 分或 0 分所表达的不会多于结果本身。

