---
title: 题目包格式
sidebar_label: 题目包格式
sidebar_position: 3
---

# 题目包格式

题目包格式插件读取其他系统导出的题目包，并给出其中的题目。其余工作由主机完成：解压压缩包，向出题人展示题目包会变成什么，并在一个事务中创建题目及其测试点、题面、附件和设置。插件本身从不写入题目。

## 声明格式

```toml
[server]
entry = "my_formats.wasm"
permissions = ["logger"]

[package_formats.polygon]
detect = ["problem.xml"]
read = [
    "problem.xml",
    "statements/*/problem-properties.json",
]
analyze = "analyze_polygon"
```

| 键 | 含义 |
| --- | --- |
| `detect` | 题目包根目录下的路径。包含其中任一路径的题目包会提供该格式。 |
| `read` | `analyze` 需要读取文本的文件的通配模式。`*` 匹配单个路径段，`**` 可跨越路径段。 |
| `analyze` | 给出方案的导出函数。 |

`package_formats.` 之后的键是格式的 id，由小写字母、数字和连字符组成。格式需要 `[server]`。若压缩包中的所有文件都位于同一个顶层文件夹中，主机会以该文件夹作为题目包的根目录，因此路径不会以该文件夹开头。

## 给出方案

`analyze` 接收 `PackageAnalyzeInput` 并返回 `PackagePlan`，两者都在 `broccoli_server_sdk::types` 中。

```rust
use broccoli_server_sdk::types::{PackageAnalyzeInput, PackagePlan, PackageTest};

#[plugin_fn]
pub fn analyze_polygon(input: String) -> FnResult<String> {
    let input: PackageAnalyzeInput = serde_json::from_str(&input)?;
    let mut plan = PackagePlan::default();
    plan.title = "A plus B".into();
    if input.has("tests/01") {
        plan.tests.push(PackageTest {
            label: "01".into(),
            input: "tests/01".into(),
            output: Some("tests/01.a".into()),
            sample: true,
            score: 0,
            group: None,
        });
    }
    Ok(serde_json::to_string(&plan)?)
}
```

`input.files` 列出题目包中的每个文件及其大小。`input.texts` 包含与 `read` 模式匹配的每个文件的文本，单个文件最多 4 MiB，总计最多 32 MiB。更大的文件会被略过，并由主机附上说明。

方案按文件在题目包中的路径引用文件，从不携带文件内容。若方案引用了题目包中不存在的文件，主机会拒绝该方案。

| 字段 | 含义 |
| --- | --- |
| `title`、`statements` | 标题，以及每种语言一份 Markdown 题面，首选语言在前。由出题人选择一份。 |
| `time_limit_ms`、`memory_limit_kb` | 限制。未给出时使用主机的默认值。 |
| `problem_type`、`checker_format` | 题目所需的键。若没有已启用的插件提供该键，题目包无法导入。 |
| `checker_source` | 作为题目检查器源文件存储的文件，每个文件带有编译时使用的文件名。 |
| `tests` | 每个测试点的编号、输入、期望输出、是否为样例、分值和所属组。分值为 0 到 10000 的整数。组只在预览中显示。 |
| `attachments` | 作为附件存储的文件。 |
| `additional_files` | 与选手程序一起编译的文件，每个文件带有其语言。 |
| `configs` | 题目范围的插件设置，按插件 id 和命名空间区分。 |
| `notes` | 出题人需要了解的内容，分为 `info`、`warning` 或 `error`。存在错误时题目包无法导入。 |

## 设置与文件

若没有已启用的插件在题目范围接受某项设置，该设置会被略过并附上说明。不符合命名空间模式的设置，或插件的 `validate` 以 `errors` 拒绝的设置，会在预览中显示为错误，该包无法导入。`validate` 以 `issues` 返回的内容是警告：题目可以导入，并在其配置问题中列出。`validate` 检查的是由题目包生成的题目，包括其测试点。

两个占位符可以让设置携带题目包中的文件。

```json
{
  "manager_sources": [
    {"filename": "manager.cpp", "hash": {"$package_blob": "check/manager.cpp"}}
  ],
  "notes": {"$package_text": "README.md"}
}
```

`$package_blob` 会存储该文件并替换为其内容哈希，即 `blob-ref` 项中 `hash` 的值。`$package_text` 会替换为该文件的文本。

题面通过 URL `package:<path>` 链接附件，例如 `![](package:statements/english/pic.png)`。主机会将该链接改写为由该文件创建的附件。

## 以出题人的语言显示说明

为每条说明指定一个以插件 id 开头的键及其参数，并以英文消息作为后备。

```rust
use broccoli_server_sdk::types::{PackageNote, PackageNoteLevel};

plan.notes.push(
    PackageNote::new(
        PackageNoteLevel::Warning,
        "my-formats.note.noStatement",
        "The package holds no statement",
    )
    .with("file", "problem.xml"),
);
```

不以插件 id 开头的键会被丢弃，此时显示消息本身。请在[翻译](./translations.md)中为每个键提供文本，并用 `<plugin-id>.packageFormat.<id>.title` 为导入页面中的每种格式命名，再用 `.hint` 说明应从其他系统导出什么。
