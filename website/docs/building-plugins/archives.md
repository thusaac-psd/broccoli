---
title: Contest archives
sidebar_label: Contest archives
sidebar_position: 3
---

# Contest archives

Organizers export finished contests into a `.zip` archive. The host writes its
own records (settings, problems, participants, submissions, judgements,
clarifications). A plugin that keeps records of its own for a contest, such as
standings, balloons or a log, adds them through `[server.archive]`. The host
never reads your tables or storage itself.

## Declare the hook

```toml
[server.archive]
function = "archive"
```

`function` is an exported function of your plugin. The host calls it for each
contest in the archive, on the server that runs the export. A plugin that
server does not serve in its published version is not called, and the archive
carries a warning naming it.

## Answer the call

The input is `broccoli_server_sdk::types::ArchiveContestInput`:

```json
{ "contest_id": 12, "cursor": null }
```

The answer is `ArchiveContestOutput`: the files to write, and a `cursor` to be
called with again for more, or `null` once you are done.

```json
{
  "files": [{ "path": "standings.json", "content": "{...}" }],
  "cursor": null
}
```

A plugin with nothing for the contest answers `{"files": []}`.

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

## Large records

Return records that run long a page at a time. Put whatever finds the next
page in `cursor` (an offset, the last id written) and the host calls again
with it. Write each page to its own file, for example `log/0001.jsonl`,
`log/0002.jsonl`.

| Limit | Value |
| --- | --- |
| File content in one answer | `ARCHIVE_ANSWER_MAX_BYTES`, 16 MiB |
| Calls for one contest | `ARCHIVE_MAX_CALLS`, 10,000 |

## Where files go

Files land in `contests/<contest>/plugins/<plugin-id>/<path>`. A `path` is one
to eight `/`-separated segments of ASCII letters, digits, `.`, `-` and `_`,
none empty and none starting with `.`, at most 200 bytes
(`types::check_archive_path`). Each path is written once per contest. Prefer
JSON, JSON Lines or CSV so the archive stays readable without your plugin.

## When something goes wrong

An archive never fails because of a plugin. If your function errors, times
out, answers a bad path, writes a path twice, answers the cursor it was called
with or exceeds a limit, the files you already returned stay, the rest is
skipped, and the archive carries a warning naming your plugin. The manifest's
`plugins` list records how many files each plugin wrote and why one stopped.

The host's records come from one consistent snapshot of the database. Your
function runs after that snapshot is read and returns your records as they
are when it runs.
