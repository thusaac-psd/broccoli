---
title: 快速开始
sidebar_label: 快速开始
sidebar_position: 1
---

# 快速开始

Broccoli 插件是一个运行在 Broccoli 服务端内部的 WebAssembly 模块，并可附带一个运行在
网页前端中的 React 包。后端模块通过宿主函数访问平台的数据库、配置与日志能力，这些能力
受其所声明的权限约束。本页将完整构建一个插件，并以随仓库发布的 `cooldown` 插件作为示例。

## 运行约束

后端代码以沙箱化的 WASM 模块形式运行。它不会打开网络套接字，也不会访问文件系统。它通过
声明的宿主函数与宿主通信，其 HTTP 处理函数返回 JSON 值，而非文件或数据流。因此，插件负责
协调与存储数据，而任何二进制内容（例如已渲染的 PDF）都必须放在独立的原生客户端中。提前
了解这一点，可以避免逆着平台的设计进行开发。

插件可以添加两类行为：

- 后端路由与钩子，使用 Rust 编写并编译为 WASM。
- 前端组件，使用 React 编写并挂载到具名的 UI 插槽中。

## 前置条件

- 带有 `wasm32-wasip1` 目标的 Rust 工具链。单独创建的插件会得到一个
  `rust-toolchain.toml`，选用带该目标的 stable Rust。在已固定工具链的项目（例如
  Broccoli 仓库）中创建的插件则使用该项目固定的工具链。
- Broccoli CLI。其 crate 名为 `broccoli-dev-cli`，安装后的可执行文件名为 `broccoli-dev`。
- 若插件包含前端，则需要 `pnpm`。
- 一个用于上传的运行中的 Broccoli 服务端。

在 Broccoli 源码仓库中安装 CLI，或直接使用离线发布包中的 `cli/broccoli-dev`：

```bash
cargo install --path packages/dev-cli
```

## 生成插件骨架

```bash
broccoli-dev plugin new my-plugin --full
```

使用 `--backend`、`--frontend` 或 `--full` 选择要生成的内容。若不带这些标志，命令会进行
询问。骨架默认生成在 `./my-plugin`，也可通过 `-o plugins/my-plugin` 写入其他位置。插件 id 就是目录名，因此目录必须与插件同名，否则命令会拒绝执行。

骨架通过本地目录依赖 Broccoli SDK，因此从不从任何地方获取 SDK。`--sdk <DIR>` 指定该目录：
Broccoli 源码仓库的 `packages/` 目录，或发布包的 `sdk/` 目录。不带 `--sdk` 时，CLI 先在插件
目录的上级目录中查找二者之一，再在自身可执行文件的上级目录中查找。在源码仓库中创建的插件使用
该仓库，从仓库构建并运行的 CLI 也是如此；发布包中的 `cli/broccoli-dev` 使用发布包的 `sdk/`。
若都找不到，命令会停止并要求传入 `--sdk`。

属于仓库 pnpm 工作区成员的前端以 `workspace:*` 依赖 web SDK。其他前端需要发布形式的包，
因为 pnpm 只在仓库工作区内解析 SDK 的 `catalog:` 版本。使用发布包时，前端依赖已按发布形式
暂存的 `sdk/web-sdk`。使用源码仓库时，骨架对 `packages/web-sdk` 运行 `pnpm pack`，并依赖其
写在前端 `package.json` 旁的 tarball，因此请先构建 web SDK（先 `pnpm install`，再
`pnpm --filter @broccoli/web-sdk build`）。

## 结构

后端插件由三个文件定义。

### plugin.toml

清单文件。它为插件命名，声明后端可执行的操作，并将事件与路由映射到导出的函数。以下是
`cooldown` 的清单，仅保留其后端部分：

```toml
name = "cooldown"
version = "0.1.0"
description = "Submission cooldown timer"

[server]
entry = "cooldown_plugin.wasm"
permissions = ["logger", "sql", "config:read"]

[[server.hooks]]
topic = "before_submission"
function = "check_cooldown"
scope = "resource"

[[server.routes]]
method = "GET"
path = "/api/plugins/cooldown/problems/{problem_id}/status"
problem = "{problem_id}"
handler = "get_cooldown_status_standalone"
```

- `entry` 是构建产物的 WASM 文件名。
- `permissions` 控制宿主访问权限。没有 `sql` 时，数据库宿主函数不可用，其余权限同理。
- 有 `sql` 时，插件的表落在它自己的模式中，宿主表对它只读。选手源代码、测试数据、程序输出和消息正文默认不可读，除非 `[server.sql] read` 列出这些列，例如 `read = ["submission.files"]`；管理员在安装插件时会看到它们。参见[插件数据库访问](../internals/plugin-database.md)。
- 钩子将一个函数订阅到平台事件，此处为 `before_submission`。
  `scope = "resource"`（默认值）表示钩子只在插件适用的范围内运行，即设置中启用了该插件的比赛或题目，以及该插件自身注册的比赛类型下的所有比赛。`scope = "global"` 表示对服务器上的所有提交运行。
- 若 `before_submission` 钩子为一次提交尝试预留了资源（例如配额中的一个名额），应在 `submission_attempt_abandoned` 事件中释放它。当某次尝试因后续钩子拒绝、写入失败或请求被丢弃而没有产生提交时，宿主会在响应请求的同时在后台发送该事件。
- 比赛插件在 `[server] practice_contest_types` 中列出它注册的、也评测练习（题目在任何比赛之外的提交）的比赛类型，例如 `practice_contest_types = ["icpc"]`。只有这样的类型才能作为题目的默认比赛类型；在其他类型下的练习提交会在入队前被宿主拒绝（`PRACTICE_NOT_JUDGED`），因此评测需要比赛的类型不要列入。
- 路由将一个 HTTP 方法与路径映射到导出的函数。`problem` 指明表示题目的路径参数：服务器在处理函数运行之前检查调用者能否读取该题目，并把题目 ID 交给处理函数。访问规则、比赛和错误参见[路由](routes.md)。
- 可选的 `[bundle]` 段落指定发布包如何提供该插件。`mode = "default"`（默认值）表示随发布包提供并默认加载；`mode = "optional"` 表示放在 `plugins-available/` 中，由运维人员通过 `enable-plugin.sh` 启用，适用于仅部分赛事需要的插件；`mode = "none"` 表示不随发布包提供，用于测试插件。

### Cargo.toml

```toml
[package]
name = "cooldown-plugin"
version = "0.1.0"
edition = "2024"

[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
broccoli-server-sdk = { path = "../../packages/server-sdk", features = ["guest"] }
extism-pdk = "1.0"
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"
```

`cdylib` crate 类型用于产出 WASM 模块。`broccoli-server-sdk` 上的 `guest` 特性会启用
代码所调用的宿主函数封装。

### src/lib.rs

导出函数使用 `#[plugin_fn]` 标注。路由处理函数以字符串形式接收请求，并返回 JSON 字符串。
`run_api_handler` 会解码请求，并向你提供类型化的 `Host` 与 `PluginHttpRequest`：

```rust
use broccoli_server_sdk::prelude::*;
use extism_pdk::{plugin_fn, FnResult};

#[plugin_fn]
pub fn get_cooldown_status_standalone(input: String) -> FnResult<String> {
    run_api_handler(&input, handle_status)
}

fn handle_status(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let user_id = req.require_user_id()?;
    let problem_id = req.problem_id()?;

    let eff = host.config.get_effective("cooldown", problem_id, None)?;

    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::json!({
            "enabled": eff.is_enabled,
            "user_id": user_id,
        })),
        per_viewer: false,
    })
}
```

响应的 `body` 是一个 `serde_json` 值。这就是 JSON 唯一约束在实践中的体现。

钩子返回一个简短的 JSON 决策，而非 HTTP 响应。`cooldown` 钩子读取自身配置，通过
`host.db` 检查上次提交时间，并返回 `{"action": "pass"}` 或一个拒绝结果：

```rust
#[plugin_fn]
pub fn check_cooldown(input: String) -> FnResult<String> {
    let host = Host::new();
    let event: BeforeSubmissionEvent = serde_json::from_str(&input)?;

    let eff = host
        .config
        .get_effective("cooldown", event.problem_id, event.contest_id)?;
    if !eff.is_enabled {
        return Ok(serde_json::to_string(&serde_json::json!({"action": "pass"}))?);
    }

    // ... query host.db for seconds since the last submission ...

    Ok(serde_json::to_string(&serde_json::json!({"action": "pass"}))?)
}
```

## 构建与安装

```bash
broccoli-dev plugin build my-plugin
```

由于清单包含 `[server]` 段，CLI 会运行 `cargo build --target wasm32-wasip1`，并将产物
复制到插件目录中 `entry` 指定的路径。添加 `--release` 可得到优化后的模块。若清单包含
`[web]` 段，CLI 还会运行前端构建；缺少 `node_modules` 时会先安装前端依赖，`--install`
则在其已存在时也执行安装命令。服务端从其插件目录或上传的归档加载插件，`plugin watch`
会替你完成上传。

## 无网络时构建

发布包的 `sdk/` 目录附带了 SDK：`server-sdk/`、`broccoli-types/` 和已打包、已构建的 `web-sdk/`；另有 `vendor/`，包含生成的后端所需的全部 crates.io crate。离线发布包中的 `cli/broccoli-dev` 会自行找到 `sdk/`；其他 `broccoli-dev` 需传入 `--sdk <bundle>/sdk`。然后让 cargo 从 `vendor/` 读取 crate：

```bash
<bundle>/cli/broccoli-dev plugin new my-plugin
mkdir -p my-plugin/.cargo
sed 's|^directory = "vendor"|directory = "<bundle>/sdk/vendor"|' \
  <bundle>/sdk/.cargo/config.toml > my-plugin/.cargo/config.toml
CARGO_NET_OFFLINE=true broccoli-dev plugin build my-plugin --install
```

`<bundle>` 须写为绝对路径。工具链需已安装 `wasm32-wasip1` 目标。前端的构建工具（`tsdown`、`tailwindcss`、`typescript`）仍来自 npm，因此请在能访问 npm 源或局域网镜像的机器上构建前端。

## 对接运行中的服务端进行迭代

先登录一次，然后监视目录。CLI 会在每次编辑后重新构建并上传新的包，替换服务端在该插件
id 下发布的版本。构建或上传失败时，它会等待你的下一次编辑，而不会反复重试：

```bash
broccoli-dev login --server http://localhost:3000
broccoli-dev plugin watch my-plugin --server http://localhost:3000
```

`broccoli-dev login` 会将凭据存储在所在平台配置目录下 `broccoli` 文件夹中的
`credentials.json`（Linux 上为 `~/.config/broccoli`），并打印确切路径。在没有浏览器的
机器上，可以用 `broccoli-dev login --server <URL> --token <TOKEN>` 保存从网页界面复制的
令牌。你可以用 `BROCCOLI_URL` 与 `BROCCOLI_TOKEN`，或在 `plugin watch` 上用 `--server`
与 `--token` 覆盖保存的登录信息。上传需要 `plugin:manage` 权限，并且服务端需开启插件上传。

## 后续方向

- 宿主能力位于 `host` 之下。使用 `host.db` 配合 `Params` 构造器进行参数化 SQL，使用
  `host.config.get_effective` 获取分层配置，使用 `host.log` 记录日志。
- 在 `plugin.toml` 中声明 `[config.<namespace>]` 段，即可在管理界面获得一个设置表单，其作用
  域可以是题目、比赛或比赛题目。参见[配置](./configuration.md)。
- 使用 web SDK 将前端组件挂载到具名插槽中。参见完整插件清单中的 `[web]` 与
  `[[web.slots]]` 段。如果有事项需要比赛工作人员处理，把 `@broccoli/web-sdk/ui` 的
  `AttentionItem` 放进 `contest-overview.attention` 插槽，没有事项时不渲染任何内容。
