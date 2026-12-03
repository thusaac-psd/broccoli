---
title: 比赛归档
sidebar_label: 比赛归档
sidebar_position: 3
---

# 比赛归档

组织者可以把结束的比赛导出为 `.zip` 归档。宿主会写入自己的记录（设置、题目、选手、提交、评测记录、提问）。插件如果为比赛保存了自己的记录，例如排行榜、气球或日志，可以通过 `[server.archive]` 将其加入归档。宿主从不直接读取插件的表或存储。

## 声明钩子

```toml
[server.archive]
function = "archive"
```

`function` 是插件导出的函数。宿主在执行导出的服务器上，为归档中的每场比赛调用该函数。该服务器未以已发布版本运行的插件不会被调用，归档会带有一条指明该插件的警告。

## 响应调用

输入为 `broccoli_server_sdk::types::ArchiveContestInput`：

```json
{ "contest_id": 12, "cursor": null }
```

返回值为 `ArchiveContestOutput`：要写入的文件，以及用于获取更多内容的 `cursor`；全部写完后返回 `null`。

```json
{
  "files": [{ "path": "standings.json", "content": "{...}" }],
  "cursor": null
}
```

如果插件在该比赛中没有任何记录，返回 `{"files": []}` 即可。

```rust
use broccoli_server_sdk::prelude::*;
use broccoli_server_sdk::types::{ArchiveContestInput, ArchiveContestOutput, ArchiveFile};

#[plugin_fn]
pub fn archive(input: String) -> FnResult<String> {
    let input: ArchiveContestInput = serde_json::from_str(&input)?;
    let host = Host::new();
    let key = format!("standings:{}", input.contest_id);
    let stored = host.storage.get_json::<serde_json::Value>(&[key.as_str()])?;
    let files = match stored.get(&key) {
        Some(standings) => vec![ArchiveFile {
            path: "standings.json".into(),
            content: serde_json::to_string_pretty(standings)?,
        }],
        None => vec![],
    };
    let answer = ArchiveContestOutput { files, cursor: None };
    Ok(serde_json::to_string(&answer)?)
}
```

## 大量记录

记录较多时应分页返回。把定位下一页所需的信息（偏移量、最后写入的 id）放入 `cursor`，宿主会带着它再次调用。每页写入单独的文件，例如 `log/0001.jsonl`、`log/0002.jsonl`。

| 限制 | 值 |
| --- | --- |
| 单次返回的文件内容 | `ARCHIVE_ANSWER_MAX_BYTES`，16 MiB |
| 单场比赛的调用次数 | `ARCHIVE_MAX_CALLS`，10,000 |

## 文件位置

文件写入 `contests/<contest>/plugins/<plugin-id>/<path>`。`path` 由 1 到 8 个以 `/` 分隔的段组成，每段只能包含 ASCII 字母、数字、`.`、`-` 和 `_`，不能为空，也不能以 `.` 开头，总长不超过 200 字节（`types::check_archive_path`）。同一场比赛中每个路径只能写入一次。建议使用 JSON、JSON Lines 或 CSV，使归档不依赖插件也能阅读。

## 出错时

归档不会因插件而失败。如果函数出错、超时、返回非法路径、重复写入同一路径、返回与调用时相同的 cursor 或超出限制，已返回的文件会保留，其余部分被跳过，归档会带有一条指明该插件的警告。manifest 的 `plugins` 列表记录每个插件写入的文件数以及中止的原因。

宿主的记录来自数据库的同一个一致快照。插件函数在读取快照之后运行，返回的是运行时的记录。
