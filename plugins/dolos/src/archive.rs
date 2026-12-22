//! Reference import policy. The browser reads these limits and the same
//! extension table from the overview. Archives never touch the filesystem.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use base64::{Engine, engine::general_purpose::STANDARD};
use broccoli_server_sdk::prelude::*;

use crate::references::{MAX_ADD, MAX_SOURCE_BYTES, NewReference};
use crate::refusal::Refusal;

// The proxy accepts 2 MiB of JSON. Leave room for base64 and its envelope.
const ZIP_BYTES: usize = 1400 * 1024;
const EXPANDED_BYTES: usize = 2 * 1024 * 1024;
const LANGUAGES: &[(&str, &str, &[&str])] = &[
    ("cpp", "C++", &["cpp", "cxx", "cc", "c++", "h", "hpp"]),
    ("c", "C", &["c"]),
    ("python3", "Python", &["py"]),
    ("java", "Java", &["java"]),
    ("javascript", "JavaScript", &["js", "mjs"]),
    ("rust", "Rust", &["rs"]),
    ("go", "Go", &["go"]),
];

/// What an import takes.
#[derive(Debug, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ImportOptions {
    pub zip_bytes: usize,
    pub source_bytes: usize,
    pub expanded_bytes: usize,
    pub max_files: usize,
    pub languages: Vec<ImportLanguage>,
}

#[derive(Debug, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ImportLanguage {
    pub id: &'static str,
    pub name: &'static str,
    pub extensions: &'static [&'static str],
}

pub fn options() -> ImportOptions {
    ImportOptions {
        zip_bytes: ZIP_BYTES,
        source_bytes: MAX_SOURCE_BYTES,
        expanded_bytes: EXPANDED_BYTES,
        max_files: MAX_ADD,
        languages: LANGUAGES
            .iter()
            .map(|(id, name, extensions)| ImportLanguage {
                id,
                name,
                extensions,
            })
            .collect(),
    }
}

pub fn supported(id: &str) -> bool {
    LANGUAGES.iter().any(|(language, _, _)| *language == id)
}

pub fn invalid() -> ApiError {
    PluginHttpResponse::refuse(
        400,
        Refusal::InvalidReference,
        "Invalid reference file, metadata or archive",
    )
    .into()
}

pub fn import(host: &Host, contest: i32, encoded: &str) -> Result<Vec<NewReference>, ApiError> {
    #[derive(serde::Deserialize)]
    struct Label {
        problem_id: i32,
        label: String,
    }
    let rows: Vec<Label> = host.db.query_with_args(
        "SELECT problem_id,label FROM contest_problem WHERE contest_id=$1",
        &[contest],
    )?;
    let labels = rows.into_iter().map(|p| (p.label, p.problem_id)).collect();
    archive(encoded, &labels)
}

fn archive(encoded: &str, labels: &HashMap<String, i32>) -> Result<Vec<NewReference>, ApiError> {
    if encoded.len() > ZIP_BYTES.div_ceil(3) * 4 {
        return Err(invalid());
    }
    let bytes = STANDARD.decode(encoded).map_err(|_| invalid())?;
    if bytes.len() > ZIP_BYTES {
        return Err(invalid());
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid())?;
    if zip.len() > MAX_ADD * 4 {
        return Err(invalid());
    }
    let mut items = Vec::new();
    let mut total = 0;
    let mut root = None;
    for i in 0..zip.len() {
        let file = zip.by_index(i).map_err(|_| invalid())?;
        let path = file.name().map_err(|_| invalid())?.into_owned();
        if file.is_dir()
            || path.starts_with("__MACOSX/")
            || path.rsplit('/').next().is_some_and(|name| {
                name == ".DS_Store"
                    || name.starts_with("._")
                    || name.eq_ignore_ascii_case("Thumbs.db")
            })
        {
            continue;
        }
        if !file.is_file()
            || file.enclosed_name().is_none()
            || file.size() > MAX_SOURCE_BYTES as u64
            || items.len() >= MAX_ADD
        {
            return Err(invalid());
        }
        let parts = path.split('/').collect::<Vec<_>>();
        if parts
            .iter()
            .any(|p| matches!(*p, "" | "." | "..") || p.contains('\\'))
        {
            return Err(invalid());
        }
        let (folder, problem, model, name) = match parts.as_slice() {
            [p, m, n] => ("", *p, *m, *n),
            [folder, p, m, n] => (*folder, *p, *m, *n),
            _ => return Err(invalid()),
        };
        if root.get_or_insert_with(|| folder.to_owned()) != folder {
            return Err(invalid());
        }
        let problem_id = *labels.get(problem).ok_or_else(|| {
            PluginHttpResponse::refuse(
                400,
                Refusal::ProblemNotInContest,
                "Unknown contest problem label",
            )
        })?;
        let extension = name
            .rsplit_once('.')
            .ok_or_else(invalid)?
            .1
            .to_ascii_lowercase();
        let &(id, _, _) = LANGUAGES
            .iter()
            .find(|(_, _, extensions)| extensions.contains(&extension.as_str()))
            .ok_or_else(invalid)?;
        let mut source = String::new();
        file.take(MAX_SOURCE_BYTES as u64 + 1)
            .read_to_string(&mut source)
            .map_err(|_| invalid())?;
        total += source.len();
        if total > EXPANDED_BYTES || source.len() > MAX_SOURCE_BYTES {
            return Err(invalid());
        }
        items.push(NewReference {
            problem_id,
            language: id.into(),
            label: format!("{model} · {name}"),
            source,
        });
    }
    if items.is_empty() {
        return Err(invalid());
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;
    fn encoded(paths: &[&str], text: &str) -> String {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in paths {
            archive
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            archive.write_all(text.as_bytes()).unwrap();
        }
        STANDARD.encode(archive.finish().unwrap().into_inner())
    }
    #[test]
    fn accepts_one_shared_root_and_skips_desktop_metadata() {
        let labels = HashMap::from([("A".into(), 2)]);
        for paths in [
            &["A/Model/a.HPP", "A/Other/b.py"][..],
            &[
                ".DS_Store",
                "set/.DS_Store",
                "set/A/Model/._a.h",
                "set/Thumbs.db",
                "set/A/Model/a.h",
                "set/A/Other/b.py",
            ],
        ] {
            let items = archive(&encoded(paths, "sample"), &labels).unwrap();
            assert_eq!(items.len(), 2);
            assert_eq!(items[0].language, "cpp");
            assert_eq!(items[1].language, "python3");
            assert_eq!(items[1].label, "Other · b.py");
        }
        for bad in [
            &["a/A/M/a.cpp", "b/A/M/b.cpp"][..],
            &["A/M/a.cpp", "nested/A/M/b.cpp"],
            &["../A/M/a.cpp"],
            &["B/M/a.cpp"],
            &["A/M/a.txt"],
        ] {
            assert!(archive(&encoded(bad, "sample"), &labels).is_err());
        }
        assert!(
            archive(
                &encoded(&["A/M/a.cpp"], &"x".repeat(MAX_SOURCE_BYTES + 1)),
                &labels
            )
            .is_err()
        );
    }
    #[test]
    fn maximum_archive_fits_proxy_including_json_and_base64() {
        let body = json!({"zip":STANDARD.encode(vec![0;ZIP_BYTES])});
        assert!(body.to_string().len() < 2 * 1024 * 1024);
        assert_eq!(options().zip_bytes, ZIP_BYTES);
        assert!(archive(&STANDARD.encode(vec![0; ZIP_BYTES + 1]), &HashMap::new()).is_err());
    }
}
