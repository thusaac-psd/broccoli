---
title: Package formats
sidebar_label: Package formats
sidebar_position: 3
---

# Package formats

A package format plugin reads a problem package another system exports and
answers the problem it holds. The host does the rest: it unpacks the archive,
shows the setter what the package becomes, and creates the problem in one
transaction with its tests, statement, attachments and settings. Your plugin
never writes a problem itself.

## Declare a format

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

| Key | Meaning |
| --- | --- |
| `detect` | Paths at the package root. The format is offered for a package that holds any of them. |
| `read` | Globs of the files whose text `analyze` receives. `*` matches within one path segment and `**` across segments. |
| `analyze` | The exported function that answers the plan. |

The key after `package_formats.` is the format's id: lowercase letters, digits
and dashes. A format needs `[server]`. When every file of the archive sits in
one top-level folder, the host roots the package inside it, so paths never
start with that folder.

## Answer a plan

`analyze` takes a `PackageAnalyzeInput` and returns a `PackagePlan`, both in
`broccoli_server_sdk::types`.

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

`input.files` lists every file of the package with its size. `input.texts`
holds the text of each file a `read` glob matches, up to 4 MiB a file and
32 MiB in all. A larger file is left out with a note from the host.

A plan names files by their path in the package and never carries their bytes.
The host refuses a plan that names a file the package does not hold.

| Field | Meaning |
| --- | --- |
| `title`, `statements` | The title, and one Markdown statement per language with the preferred first. The setter picks one. |
| `time_limit_ms`, `memory_limit_kb` | The limits. Absent ones take the host's defaults. |
| `problem_type`, `checker_format` | The keys the problem needs. A key no enabled plugin provides keeps the package from importing. |
| `checker_source` | Files stored as the problem's checker source, each with the name it compiles under. |
| `tests` | Each test's label, input, expected output, sample flag, score and group. A score is a whole number from 0 to 10000. The group only shows in the preview. |
| `attachments` | Files stored as attachments. |
| `additional_files` | Files compiled with solutions, each with its language. |
| `configs` | Plugin settings at problem scope, each by plugin id and namespace. |
| `notes` | What the setter should know, each an `info`, `warning` or `error`. An error keeps the package from importing. |

## Settings and files

A setting no enabled plugin takes at problem scope is left out with a note. One
that fails its namespace's schema, or that its plugin's `validate` answers
with `errors`, is an error in the preview and keeps the package from
importing. What `validate` answers as `issues` is a warning: the problem
imports and lists it among its config issues. `validate` runs against the
problem as the package makes it, with its tests.

Two placeholders let a setting carry a package file.

```json
{
  "manager_sources": [
    {"filename": "manager.cpp", "hash": {"$package_blob": "check/manager.cpp"}}
  ],
  "notes": {"$package_text": "README.md"}
}
```

`$package_blob` stores the file and becomes its content hash, the value a
`blob-ref` item's `hash` holds. `$package_text` becomes the file's text.

A statement links an attachment by the URL `package:<path>`, such as
`![](package:statements/english/pic.png)`. The host rewrites the link to the
attachment it creates from that file.

## Notes in the setter's language

Give each note a key under your plugin id and its parameters, with the English
message as the fallback.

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

A key that does not start with your plugin id is dropped, so the message
shows. Word each key in your [translations](./translations.md), and name each
format for the import page with `<plugin-id>.packageFormat.<id>.title` and a
`.hint` that says what to export from the other system.
