//! Polygon packages (Codeforces too): `problem.xml` describes the problem,
//! `tests/` holds the tests (all of them in a full package, only the manual
//! ones in a standard one), `files/` the checker, interactor and resources,
//! and `statements/` the statements in LaTeX, section by section in each
//! language's `problem-properties.json`.

use std::collections::{BTreeMap, BTreeSet};

use broccoli_server_sdk::types::{
    PACKAGE_LINK_SCHEME, PackageAdditionalFile, PackageAnalyzeInput, PackageFile, PackagePlan,
    PackageStatement, PackageTest,
};
use roxmltree::{Document, Node};

use crate::common::{
    Communication, Rounding, Subtask, apply_subtasks, attach, basename, communication_config,
    dirname, error, image_missing, info, join, language_of, spread_scores, statement_markdown,
    unlink_package_file, warning,
};
use crate::latex;
use crate::stack;

/// The BCP 47 tag of a Polygon statement language.
pub fn language_tag(language: &str) -> String {
    match language {
        "english" => "en",
        "russian" => "ru",
        "chinese" => "zh-CN",
        "ukrainian" => "uk",
        "polish" => "pl",
        "french" => "fr",
        "german" => "de",
        "spanish" => "es",
        "portuguese" => "pt",
        "italian" => "it",
        "japanese" => "ja",
        "korean" => "ko",
        "vietnamese" => "vi",
        "kazakh" => "kk",
        "azerbaijani" => "az",
        "armenian" => "hy",
        "uzbek" => "uz",
        "persian" => "fa",
        "arabic" => "ar",
        "indonesian" => "id",
        "turkish" => "tr",
        "romanian" => "ro",
        "hungarian" => "hu",
        "czech" => "cs",
        "georgian" => "ka",
        "belarusian" => "be",
        other => other,
    }
    .to_string()
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

fn children<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(move |c| c.has_tag_name(name))
}

fn text_of(node: Option<Node>) -> Option<String> {
    node.and_then(|n| n.text()).map(|t| t.trim().to_string())
}

/// A Polygon path pattern (`tests/%02d`) with test number `index`.
pub fn fill_pattern(pattern: &str, index: usize) -> String {
    let mut out = String::new();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut spec = String::new();
        while let Some(&d) = chars.peek() {
            if d.is_ascii_digit() {
                spec.push(d);
                chars.next();
            } else {
                break;
            }
        }
        match chars.next() {
            Some('d') => {
                // No real path pads past a few digits; a huge width would
                // only allocate.
                let width: usize = spec.parse().unwrap_or(0).min(32);
                if spec.starts_with('0') {
                    out.push_str(&format!("{index:0width$}"));
                } else {
                    out.push_str(&format!("{index:width$}"));
                }
            }
            Some('%') => out.push('%'),
            Some(other) => {
                out.push('%');
                out.push_str(&spec);
                out.push(other);
            }
            None => out.push('%'),
        }
    }
    out
}

/// One test of the testset, as `problem.xml` lists it.
struct XmlTest {
    sample: bool,
    points: Option<f64>,
    group: Option<String>,
    generated: bool,
}

/// One group of the testset.
struct XmlGroup {
    name: String,
    points: Option<f64>,
    each_test: bool,
    depends_on: Vec<String>,
}

pub fn analyze(input: &PackageAnalyzeInput) -> PackagePlan {
    let mut plan = PackagePlan::default();
    let Some(xml) = input.text("problem.xml") else {
        plan.notes
            .push(error("unreadable", "problem.xml could not be read").with("file", "problem.xml"));
        return plan;
    };
    let document = match Document::parse(xml.trim_start_matches('\u{feff}')) {
        Ok(document) => document,
        Err(e) => {
            plan.notes.push(
                error(
                    "invalidDescriptor",
                    format!("problem.xml is not valid XML: {e}"),
                )
                .with("file", "problem.xml")
                .with("error", e),
            );
            return plan;
        }
    };
    let root = document.root_element();
    plan.title = root
        .attribute("short-name")
        .unwrap_or("Problem")
        .to_string();
    let names: BTreeMap<String, String> = child(root, "names")
        .into_iter()
        .flat_map(|names| children(names, "name"))
        .filter_map(|n| {
            Some((
                n.attribute("language")?.to_string(),
                n.attribute("value")?.to_string(),
            ))
        })
        .collect();
    if let Some(name) = names.get("english").or_else(|| names.values().next()) {
        plan.title = name.clone();
    }

    let judging = child(root, "judging");
    if let Some(judging) = judging {
        let file = |attr| {
            judging
                .attribute(attr)
                .filter(|f| !f.is_empty() && *f != "stdin" && *f != "stdout")
        };
        if let Some(name) = file("input-file").or(file("output-file")) {
            plan.notes.push(
                warning(
                    "fileIo",
                    format!("Solutions read and write the files {name} on Polygon; here they use standard input and output"),
                )
                .with("file", name),
            );
        }
    }
    let testset = judging.and_then(|j| {
        children(j, "testset")
            .find(|t| t.attribute("name") == Some("tests"))
            .or_else(|| children(j, "testset").next())
    });
    let interactive = child(root, "assets")
        .and_then(|a| child(a, "interactor"))
        .is_some();
    match testset {
        Some(testset) => read_testset(input, testset, interactive, &mut plan),
        None => plan
            .notes
            .push(error("noTestset", "problem.xml defines no testset")),
    }

    read_assets(input, root, &mut plan);
    read_statements(input, root, &names, &mut plan);
    plan
}

fn read_testset(
    input: &PackageAnalyzeInput,
    testset: Node,
    interactive: bool,
    plan: &mut PackagePlan,
) {
    plan.time_limit_ms = text_of(child(testset, "time-limit")).and_then(|t| t.parse().ok());
    plan.memory_limit_kb = text_of(child(testset, "memory-limit"))
        .and_then(|m| m.parse::<i64>().ok())
        .and_then(|bytes| i32::try_from(bytes / 1024).ok());
    let input_pattern =
        text_of(child(testset, "input-path-pattern")).unwrap_or_else(|| "tests/%02d".into());
    let answer_pattern =
        text_of(child(testset, "answer-path-pattern")).unwrap_or_else(|| "tests/%02d.a".into());

    let tests: Vec<XmlTest> = child(testset, "tests")
        .into_iter()
        .flat_map(|t| children(t, "test"))
        .map(|t| XmlTest {
            sample: t.attribute("sample") == Some("true"),
            points: t.attribute("points").and_then(|p| p.parse().ok()),
            group: t.attribute("group").map(str::to_string),
            generated: t.attribute("method") == Some("generated"),
        })
        .collect();
    let groups: Vec<XmlGroup> = child(testset, "groups")
        .into_iter()
        .flat_map(|g| children(g, "group"))
        .filter_map(|g| {
            Some(XmlGroup {
                name: g.attribute("name")?.to_string(),
                points: g.attribute("points").and_then(|p| p.parse().ok()),
                each_test: g.attribute("points-policy") == Some("each-test"),
                depends_on: child(g, "dependencies")
                    .into_iter()
                    .flat_map(|d| children(d, "dependency"))
                    .filter_map(|d| d.attribute("group").map(str::to_string))
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect(),
            })
        })
        .collect();

    let width = tests.len().to_string().len().max(2);
    // The points of each test the plan holds, as the package states them.
    let mut exact: Vec<f64> = Vec::new();
    let mut missing_inputs = 0usize;
    let mut missing_generated = 0usize;
    let mut missing_answers = 0usize;
    for (i, test) in tests.iter().enumerate() {
        let index = i + 1;
        let input_path = fill_pattern(&input_pattern, index);
        if !input.has(&input_path) {
            if test.generated {
                missing_generated += 1;
            } else {
                missing_inputs += 1;
            }
            continue;
        }
        let answer = fill_pattern(&answer_pattern, index);
        let output = if input.has(&answer) {
            Some(answer)
        } else if interactive {
            None
        } else {
            missing_answers += 1;
            continue;
        };
        exact.push(test.points.unwrap_or(0.0));
        plan.tests.push(PackageTest {
            label: format!("{index:0width$}"),
            input: input_path,
            output,
            sample: test.sample,
            score: 0,
            group: test.group.clone().filter(|g| !g.is_empty()),
        });
    }
    if missing_generated > 0 {
        plan.notes.push(
            error(
                "generatedTestsMissing",
                format!(
                    "{missing_generated} generated tests are not in the package. On Polygon, build a full package (Package > Full) and import the Linux one"
                ),
            )
            .with("count", missing_generated),
        );
    }
    if missing_inputs > 0 {
        plan.notes.push(
            error(
                "testsMissing",
                format!("{missing_inputs} tests problem.xml lists are not in the package"),
            )
            .with("count", missing_inputs),
        );
    }
    if missing_answers > 0 {
        plan.notes.push(
            error(
                "answersMissing",
                format!(
                    "{missing_answers} tests have no answer file. On Polygon, build a full package, which holds the answers the main solution gives"
                ),
            )
            .with("count", missing_answers),
        );
    }

    let any_points = tests.iter().any(|t| t.points.is_some_and(|p| p > 0.0));
    let is_scored = |g: &XmlGroup| {
        let total: f64 = tests
            .iter()
            .filter(|t| t.group.as_deref() == Some(&g.name))
            .filter_map(|t| t.points)
            .sum();
        g.points.unwrap_or(total).max(total) > 0.0
    };
    // The groups with points, and every one they wait for, directly or
    // through others: a group worth nothing still gates them.
    let mut needed: BTreeSet<&str> = BTreeSet::new();
    let mut waiting: Vec<&XmlGroup> = groups.iter().filter(|g| is_scored(g)).collect();
    while let Some(group) = waiting.pop() {
        if needed.insert(&group.name) {
            waiting.extend(groups.iter().filter(|g| group.depends_on.contains(&g.name)));
        }
    }
    let everything: Vec<usize> = (0..plan.tests.len()).collect();
    let mut rounding = Rounding::default();
    rounding.award(plan, &everything, &exact);
    if !needed.is_empty() {
        let mut rounding = Rounding::default();
        let subtask_name = |group: &String| format!("Group {group}");
        let mut subtasks = Vec::new();
        for group in groups.iter().filter(|g| needed.contains(g.name.as_str())) {
            let members: Vec<usize> = everything
                .iter()
                .copied()
                .filter(|i| plan.tests[*i].group.as_deref() == Some(&group.name))
                .collect();
            let points: Vec<f64> = members.iter().map(|i| exact[*i]).collect();
            let total: f64 = points.iter().sum();
            let sums = group.each_test && total > 0.0;
            if sums {
                rounding.award(plan, &members, &points);
            }
            subtasks.push(Subtask {
                name: subtask_name(&group.name),
                method: if sums {
                    stack::SUM
                } else {
                    stack::ALL_OR_NOTHING
                },
                max_score: if group.each_test {
                    total
                } else {
                    group.points.unwrap_or(total)
                },
                labels: members
                    .iter()
                    .map(|i| plan.tests[*i].label.clone())
                    .collect(),
                depends_on: group.depends_on.iter().map(subtask_name).collect(),
            });
        }
        rounding.note(plan, true);
        apply_subtasks(plan, &subtasks);
    } else if any_points {
        rounding.note(plan, false);
    } else {
        spread_scores(&mut plan.tests);
    }
}

/// The files a C or C++ source includes in quotes. Those a standard library
/// has under the same name (`"vector"`, `"bits/stdc++.h"`) are not the
/// package's.
fn quoted_includes(source: &str) -> impl Iterator<Item = &str> {
    source
        .lines()
        .filter_map(|line| {
            let directive = line.trim_start().strip_prefix('#')?.trim_start();
            let name = directive.strip_prefix("include")?.trim_start();
            name.strip_prefix('"')?
                .split_once('"')
                .map(|(name, _)| name)
        })
        .filter(|name| name.contains('.') && !name.starts_with("bits/"))
}

/// Adds the package's headers that `source` includes, directly or through
/// others, to `sources`, noting each it lacks. A source here is a flat set
/// of files, so an include that names a folder cannot be found.
fn bundle_includes(
    input: &PackageAnalyzeInput,
    source: &str,
    sources: &mut Vec<PackageFile>,
    plan: &mut PackagePlan,
) {
    let mut unread = vec![source.to_string()];
    let mut met: BTreeSet<String> = BTreeSet::from(["testlib.h".to_string()]);
    while let Some(path) = unread.pop() {
        for name in input.text(&path).into_iter().flat_map(quoted_includes) {
            if !met.insert(name.to_string()) {
                continue;
            }
            let found = [join(dirname(&path), name), join("files", name)]
                .into_iter()
                .find(|p| !name.contains('/') && input.has(p));
            match found {
                Some(found) => {
                    unread.push(found.clone());
                    sources.push(PackageFile {
                        path: found,
                        filename: name.to_string(),
                    });
                }
                None => plan.notes.push(
                    warning(
                        "includeMissing",
                        format!("{path} includes {name}, which is not beside it in the package; add it to the source in the editor"),
                    )
                    .with("source", &path)
                    .with("file", name),
                ),
            }
        }
    }
}

fn no_testlib() -> broccoli_server_sdk::types::PackageNote {
    warning(
        "noTestlib",
        "The package holds no testlib.h, which its checker or interactor includes; add it to the source in the editor",
    )
}

fn read_assets(input: &PackageAnalyzeInput, root: Node, plan: &mut PackagePlan) {
    let assets = child(root, "assets");
    let resources: Vec<(String, Option<String>, bool)> = child(root, "files")
        .and_then(|f| child(f, "resources"))
        .into_iter()
        .flat_map(|r| children(r, "file"))
        .filter_map(|f| {
            let path = f.attribute("path")?.to_string();
            let for_solutions = child(f, "assets").is_some_and(|a| {
                children(a, "asset").any(|a| a.attribute("name") == Some("solution"))
            });
            Some((path, f.attribute("type").map(str::to_string), for_solutions))
        })
        .collect();
    let testlib = resources
        .iter()
        .map(|(path, _, _)| path.as_str())
        .find(|path| basename(path) == "testlib.h")
        .filter(|path| input.has(path))
        .map(str::to_string)
        .or_else(|| {
            input
                .has("files/testlib.h")
                .then(|| "files/testlib.h".to_string())
        });

    // Files compiled with solutions: graders and their headers.
    for (path, kind, for_solutions) in &resources {
        if !for_solutions || !input.has(path) {
            continue;
        }
        let language = kind
            .as_deref()
            .and_then(|k| k.split('.').next())
            .and_then(|k| match k {
                "cpp" | "h" => Some("cpp"),
                "c" => Some("c"),
                "java" => Some("java"),
                "python" => Some("python3"),
                _ => None,
            })
            .or_else(|| language_of(path));
        match language {
            Some(language) => plan.additional_files.push(PackageAdditionalFile {
                path: path.clone(),
                language: language.into(),
                filename: basename(path).to_string(),
            }),
            None => plan.notes.push(
                warning("graderLanguage", format!("{path} is compiled with solutions, but its language is unknown, so it is left out"))
                    .with("file", path),
            ),
        }
    }

    let source_of = |node: Option<Node>| -> Option<(String, String)> {
        let source = child(node?, "source")?;
        Some((
            source.attribute("path")?.to_string(),
            source.attribute("type").unwrap_or("").to_string(),
        ))
    };
    let interactor = source_of(assets.and_then(|a| child(a, "interactor")));
    if let Some((path, _)) = interactor {
        plan.problem_type = Some(stack::INTERACTIVE.into());
        let mut sources = vec![PackageFile {
            path: path.clone(),
            filename: basename(&path).to_string(),
        }];
        match &testlib {
            Some(testlib) => sources.push(PackageFile {
                path: testlib.clone(),
                filename: "testlib.h".into(),
            }),
            None => plan.notes.push(no_testlib()),
        }
        bundle_includes(input, &path, &mut sources, plan);
        let language = language_of(&path).unwrap_or("cpp");
        plan.configs.push(communication_config(
            &sources,
            language,
            Communication {
                processes: 1,
                fifo_args: false,
                testlib: true,
            },
        ));
        if assets.and_then(|a| child(a, "checker")).is_some() {
            plan.notes.push(warning(
                "interactorChecker",
                "Polygon also runs a checker on what the interactor writes; here the interactor's own verdict decides, so make sure it judges the answer",
            ));
        }
        return;
    }

    plan.problem_type = Some(stack::BATCH.into());
    let checker = assets.and_then(|a| child(a, "checker"));
    let name = checker
        .and_then(|c| c.attribute("name"))
        .unwrap_or("")
        .to_string();
    match source_of(checker) {
        Some((path, kind))
            if language_of(&path).is_some_and(|l| l == "cpp" || l == "c")
                || kind.starts_with("cpp")
                || kind.starts_with("c.") =>
        {
            plan.checker_format = Some(stack::TESTLIB.into());
            let filename = if language_of(&path) == Some("c") {
                "check.c"
            } else {
                "check.cpp"
            };
            plan.checker_source.push(PackageFile {
                path: path.clone(),
                filename: filename.into(),
            });
            match &testlib {
                Some(testlib) => plan.checker_source.push(PackageFile {
                    path: testlib.clone(),
                    filename: "testlib.h".into(),
                }),
                None => plan.notes.push(no_testlib()),
            }
            let mut headers = Vec::new();
            bundle_includes(input, &path, &mut headers, plan);
            plan.checker_source.extend(headers);
            let shown = if name.is_empty() {
                "check.cpp".to_string()
            } else {
                name
            };
            plan.notes.push(
                info(
                    "checker",
                    format!("The checker {shown} runs as a testlib checker"),
                )
                .with("name", shown),
            );
        }
        Some((path, kind)) => {
            plan.checker_format = Some(stack::TESTLIB.into());
            plan.notes.push(
                error(
                    "checkerLanguage",
                    format!("The checker {path} is written in {kind}; checkers here compile from C or C++, so port it and import the package again"),
                )
                .with("file", path)
                .with("language", kind),
            );
        }
        None => {
            plan.checker_format = Some(stack::TOKENS.into());
            plan.notes.push(info(
                "defaultChecker",
                "The package names no checker; outputs are compared token by token",
            ));
        }
    }
}

fn read_statements(
    input: &PackageAnalyzeInput,
    root: Node,
    names: &BTreeMap<String, String>,
    plan: &mut PackagePlan,
) {
    let mut languages: Vec<String> = child(root, "statements")
        .into_iter()
        .flat_map(|s| children(s, "statement"))
        .filter_map(|s| s.attribute("language").map(str::to_string))
        .collect();
    languages.extend(names.keys().cloned());
    let mut seen = std::collections::BTreeSet::new();
    languages.retain(|l| seen.insert(l.clone()));
    languages.sort_by_key(|l| l != "english");

    for language in &languages {
        let tag = language_tag(language);
        let properties = format!("statements/{language}/problem-properties.json");
        let sections_dir = format!("statement-sections/{language}");
        let (dir, sections): (String, BTreeMap<&str, String>) =
            if let Some(json) = input.text(&properties) {
                let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
                    plan.notes.push(
                        warning(
                            "statementUnreadable",
                            format!("{properties} could not be read"),
                        )
                        .with("file", &properties),
                    );
                    continue;
                };
                let field = |key: &str| value.get(key).and_then(|v| v.as_str()).map(str::to_string);
                let mut sections = BTreeMap::new();
                for key in [
                    "name",
                    "legend",
                    "input",
                    "output",
                    "interaction",
                    "scoring",
                    "notes",
                ] {
                    if let Some(text) = field(key) {
                        sections.insert(key, text);
                    }
                }
                (format!("statements/{language}"), sections)
            } else {
                let mut sections = BTreeMap::new();
                for key in [
                    "name",
                    "legend",
                    "input",
                    "output",
                    "interaction",
                    "scoring",
                    "notes",
                ] {
                    if let Some(text) = input.text(&format!("{sections_dir}/{key}.tex")) {
                        sections.insert(key, text.to_string());
                    }
                }
                if sections.is_empty() {
                    continue;
                }
                (sections_dir, sections)
            };

        let convert = |text: &str| {
            let mut images = Vec::new();
            let markdown = latex::to_markdown(text, &mut |file| {
                images.push(join(&dir, file));
                format!("{PACKAGE_LINK_SCHEME}{}", join(&dir, file))
            });
            (markdown, images)
        };
        let mut images = Vec::new();
        let mut section = |key: &str| {
            sections.get(key).map(|text| {
                let (markdown, found) = convert(text);
                images.extend(found);
                markdown
            })
        };
        let legend = section("legend");
        let input_text = section("input");
        let output_text = section("output");
        let interaction = section("interaction");
        let scoring = section("scoring");
        let notes = section("notes");
        let mut content = statement_markdown(
            &tag,
            legend.as_deref(),
            input_text.as_deref(),
            output_text.as_deref(),
            interaction.as_deref(),
            scoring.as_deref(),
            notes.as_deref(),
        );
        for image in images {
            if input.has(&image) {
                attach(plan, &image, &tag);
            } else {
                plan.notes.push(image_missing(&image));
                content = unlink_package_file(&content, &image);
            }
        }
        let title = sections
            .get("name")
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .or_else(|| names.get(language).cloned())
            .unwrap_or_else(|| plan.title.clone());
        plan.statements.push(PackageStatement {
            language: tag,
            title,
            content,
        });
    }

    if plan.statements.is_empty() {
        // A PDF statement, linked from the problem.
        let pdf = child(root, "statements")
            .into_iter()
            .flat_map(|s| children(s, "statement"))
            .filter(|s| s.attribute("type") == Some("application/pdf"))
            .find_map(|s| {
                Some((
                    s.attribute("path")?.to_string(),
                    s.attribute("language").unwrap_or("english").to_string(),
                ))
            })
            .filter(|(path, _)| input.has(path));
        match pdf {
            Some((path, language)) => {
                let tag = language_tag(&language);
                let filename = attach(plan, &path, &tag);
                plan.statements.push(PackageStatement {
                    language: tag,
                    title: plan.title.clone(),
                    content: format!("[{filename}]({PACKAGE_LINK_SCHEME}{path})"),
                });
                plan.notes.push(info(
                    "pdfStatement",
                    "The statement is the package's PDF, linked from the problem",
                ));
            }
            None => plan.notes.push(warning(
                "noStatement",
                "The package holds no statement; write one in the editor",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::test_input as input;
    use broccoli_server_sdk::types::PackageNoteLevel;

    const XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<problem revision="3" short-name="a-plus-b">
  <names>
    <name language="russian" value="А плюс Б"/>
    <name language="english" value="A plus B"/>
  </names>
  <statements>
    <statement language="english" path="statements/english/problem.tex" type="application/x-tex"/>
    <statement language="russian" path="statements/russian/problem.tex" type="application/x-tex"/>
  </statements>
  <judging input-file="" output-file="">
    <testset name="tests">
      <time-limit>2000</time-limit>
      <memory-limit>268435456</memory-limit>
      <test-count>4</test-count>
      <input-path-pattern>tests/%02d</input-path-pattern>
      <answer-path-pattern>tests/%02d.a</answer-path-pattern>
      <tests>
        <test method="manual" sample="true" group="0" points="0"/>
        <test method="manual" group="1" points="20"/>
        <test method="generated" cmd="gen 1" group="1" points="20"/>
        <test method="generated" cmd="gen 2" group="2" points="15"/>
      </tests>
      <groups>
        <group name="0" points="0" points-policy="each-test"/>
        <group name="1" points="40" points-policy="complete-group"/>
        <group name="2" points="60" points-policy="each-test"/>
      </groups>
    </testset>
  </judging>
  <files>
    <resources>
      <file path="files/testlib.h" type="h.g++"/>
      <file path="files/grader.cpp" type="cpp.g++17"><assets><asset name="solution"/></assets></file>
    </resources>
  </files>
  <assets>
    <checker name="std::ncmp.cpp" type="testlib">
      <source path="files/check.cpp" type="cpp.g++17"/>
    </checker>
  </assets>
</problem>"#;

    fn full_package() -> Vec<(&'static str, &'static str)> {
        vec![
            ("problem.xml", XML),
            ("tests/01", "1 2\n"),
            ("tests/01.a", "3\n"),
            ("tests/02", "2 2\n"),
            ("tests/02.a", "4\n"),
            ("tests/03", "5 5\n"),
            ("tests/03.a", "10\n"),
            ("tests/04", "0 0\n"),
            ("tests/04.a", "0\n"),
            ("files/testlib.h", "// testlib\n"),
            ("files/check.cpp", "#include \"testlib.h\"\n"),
            ("files/grader.cpp", "int main() {}\n"),
            (
                "statements/english/problem-properties.json",
                r#"{"name":"A plus B","legend":"Add \\textbf{two} numbers $a$ and $b$.\n\n\\includegraphics{pic.png}","input":"Two integers.","output":"Their sum.","notes":""}"#,
            ),
            ("statements/english/pic.png", "png"),
            (
                "statements/russian/problem-properties.json",
                r#"{"name":"А плюс Б","legend":"Сложите числа.","input":"Два числа.","output":"Сумма."}"#,
            ),
        ]
    }

    /// The full package with `from` in its problem.xml replaced by `to`.
    fn package_with(from: &str, to: &str) -> Vec<(&'static str, &'static str)> {
        assert!(XML.contains(from));
        let xml: &'static str = Box::leak(XML.replace(from, to).into_boxed_str());
        let mut files = full_package();
        files[0] = ("problem.xml", xml);
        files
    }

    #[test]
    fn group_dependencies_are_kept_through_groups_worth_nothing() {
        let plan = analyze(&input(&package_with(
            r#"<group name="1" points="40" points-policy="complete-group"/>"#,
            r#"<group name="1" points="40" points-policy="complete-group"><dependencies><dependency group="0"/></dependencies></group>"#,
        )));
        assert_eq!(
            plan.configs[0].config["subtasks"],
            serde_json::json!([
                {"name": "Group 0", "scoring_method": "all_or_nothing", "max_score": 0.0, "test_cases": ["01"]},
                {"name": "Group 1", "scoring_method": "all_or_nothing", "max_score": 40.0, "test_cases": ["02", "03"], "depends_on": ["Group 0"]},
                {"name": "Group 2", "scoring_method": "sum", "max_score": 15.0, "test_cases": ["04"]}
            ])
        );
        crate::common::tests::assert_subtask_points(&plan);
    }

    #[test]
    fn a_group_with_points_and_no_tests_is_left_out() {
        let plan = analyze(&input(&package_with(
            "</groups>",
            r#"<group name="3" points="5" points-policy="complete-group"/></groups>"#,
        )));
        let subtasks = plan.configs[0].config["subtasks"].as_array().unwrap();
        assert_eq!(subtasks.len(), 2);
        assert!(
            plan.notes
                .iter()
                .any(|n| n.key.ends_with(".emptySubtasks") && n.params["names"] == "Group 3")
        );
    }

    #[test]
    fn the_headers_a_checker_includes_come_with_it() {
        let mut files = full_package();
        files.retain(|(p, _)| *p != "files/check.cpp");
        files.extend([
            (
                "files/check.cpp",
                "#include \"testlib.h\"\n#include <vector>\n# include \"geo.h\"\n#include \"bits/stdc++.h\"\n",
            ),
            ("files/geo.h", "#include \"point.h\"\n#include \"gone.h\"\n"),
            ("files/point.h", "#include \"geo.h\"\n"),
            ("files/unused.h", ""),
        ]);
        let plan = analyze(&input(&files));
        let names: Vec<&str> = plan
            .checker_source
            .iter()
            .map(|f| f.filename.as_str())
            .collect();
        assert_eq!(names, ["check.cpp", "testlib.h", "geo.h", "point.h"]);
        let missing: Vec<&str> = plan
            .notes
            .iter()
            .filter(|n| n.key.ends_with(".includeMissing"))
            .map(|n| n.params["file"].as_str())
            .collect();
        assert_eq!(missing, ["gone.h"]);
    }

    #[test]
    fn a_full_package_imports_its_tests_groups_checker_and_statements() {
        let plan = analyze(&input(&full_package()));
        assert!(
            plan.notes
                .iter()
                .all(|n| n.level != PackageNoteLevel::Error),
            "{:?}",
            plan.notes
        );
        assert_eq!(plan.title, "A plus B");
        assert_eq!(plan.time_limit_ms, Some(2000));
        assert_eq!(plan.memory_limit_kb, Some(262_144));
        assert_eq!(plan.problem_type.as_deref(), Some("batch"));
        assert_eq!(plan.checker_format.as_deref(), Some("testlib"));
        let checker: Vec<(&str, &str)> = plan
            .checker_source
            .iter()
            .map(|f| (f.path.as_str(), f.filename.as_str()))
            .collect();
        assert_eq!(
            checker,
            [
                ("files/check.cpp", "check.cpp"),
                ("files/testlib.h", "testlib.h")
            ]
        );

        let tests: Vec<(&str, bool, i32, Option<&str>)> = plan
            .tests
            .iter()
            .map(|t| (t.label.as_str(), t.sample, t.score, t.group.as_deref()))
            .collect();
        assert_eq!(
            tests,
            [
                ("01", true, 0, Some("0")),
                ("02", false, 20, Some("1")),
                ("03", false, 20, Some("1")),
                ("04", false, 15, Some("2")),
            ]
        );
        assert_eq!(plan.tests[0].output.as_deref(), Some("tests/01.a"));

        let subtasks = &plan.configs[0];
        assert_eq!(
            (subtasks.plugin.as_str(), subtasks.namespace.as_str()),
            ("ioi", "task")
        );
        assert_eq!(
            subtasks.config["subtasks"],
            serde_json::json!([
                {"name": "Group 1", "scoring_method": "all_or_nothing", "max_score": 40.0, "test_cases": ["02", "03"]},
                {"name": "Group 2", "scoring_method": "sum", "max_score": 15.0, "test_cases": ["04"]}
            ])
        );
        crate::common::tests::assert_subtask_points(&plan);

        assert_eq!(plan.additional_files.len(), 1);
        assert_eq!(plan.additional_files[0].language, "cpp");

        assert_eq!(plan.statements.len(), 2);
        let english = &plan.statements[0];
        assert_eq!(english.language, "en");
        assert_eq!(
            english.content,
            "Add **two** numbers $a$ and $b$.\n\n![](package:statements/english/pic.png)\n\n## Input\n\nTwo integers.\n\n## Output\n\nTheir sum."
        );
        assert_eq!(plan.statements[1].language, "ru");
        assert_eq!(plan.statements[1].title, "А плюс Б");
        assert!(plan.statements[1].content.contains("## Входные данные"));
        assert_eq!(plan.attachments.len(), 1);
        assert_eq!(plan.attachments[0].filename, "pic.png");
    }

    #[test]
    fn a_standard_package_without_generated_tests_says_to_build_a_full_one() {
        let files: Vec<_> = full_package()
            .into_iter()
            .filter(|(p, _)| !p.starts_with("tests/03") && !p.starts_with("tests/04"))
            .collect();
        let plan = analyze(&input(&files));
        let missing = plan
            .notes
            .iter()
            .find(|n| n.key == "problem-importers.note.generatedTestsMissing")
            .expect("a note");
        assert_eq!(missing.level, PackageNoteLevel::Error);
        assert_eq!(missing.params["count"], "2");
        assert_eq!(plan.tests.len(), 2, "only the tests the package holds");
    }

    #[test]
    fn a_testlib_interactor_imports_as_an_interactive_problem() {
        let xml = XML.replace(
            "<checker name",
            "<interactor><source path=\"files/interactor.cpp\" type=\"cpp.g++17\"/></interactor><checker name",
        );
        let mut files = full_package();
        files[0] = ("problem.xml", Box::leak(xml.into_boxed_str()));
        files.push(("files/interactor.cpp", "// interactor"));
        let plan = analyze(&input(&files));
        assert_eq!(plan.problem_type.as_deref(), Some("interactive"));
        assert!(plan.checker_source.is_empty());
        let config = plan
            .configs
            .iter()
            .find(|c| c.plugin == "communication-evaluator")
            .expect("the interactor's settings");
        assert_eq!(config.config["communication_mode"], "redirect");
        assert_eq!(config.config["num_processes"], 1);
        // The interactor runs as it does on Polygon, so nothing keeps the
        // package from importing.
        assert_eq!(config.config["manager_protocol"], "testlib");
        assert!(
            !plan
                .notes
                .iter()
                .any(|n| n.level == PackageNoteLevel::Error),
            "{:?}",
            plan.notes
        );
        assert_eq!(
            config.config["manager_sources"][0]["hash"]["$package_blob"],
            "files/interactor.cpp"
        );
        assert!(
            plan.notes
                .iter()
                .any(|n| n.key == "problem-importers.note.interactorChecker")
        );
    }

    #[test]
    fn a_checker_that_does_not_compile_here_is_an_error() {
        let xml = XML.replace(
            "<source path=\"files/check.cpp\" type=\"cpp.g++17\"/>",
            "<source path=\"files/check.py\" type=\"python.3\"/>",
        );
        let mut files = full_package();
        files[0] = ("problem.xml", Box::leak(xml.into_boxed_str()));
        let plan = analyze(&input(&files));
        assert!(
            plan.notes
                .iter()
                .any(|n| n.key == "problem-importers.note.checkerLanguage"
                    && n.level == PackageNoteLevel::Error),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn tests_without_points_share_100() {
        let xml = XML
            .replace(" points=\"0\"", "")
            .replace(" points=\"20\"", "")
            .replace(" points=\"15\"", "")
            .replace(" points=\"40\"", "")
            .replace(" points=\"60\"", "");
        let mut files = full_package();
        files[0] = ("problem.xml", Box::leak(xml.into_boxed_str()));
        let plan = analyze(&input(&files));
        assert!(plan.configs.is_empty(), "{:?}", plan.configs);
        let scores: Vec<i32> = plan.tests.iter().map(|t| t.score).collect();
        assert_eq!(scores, [0, 34, 33, 33]);
    }

    #[test]
    fn patterns_fill_test_numbers() {
        assert_eq!(fill_pattern("tests/%02d", 3), "tests/03");
        assert_eq!(fill_pattern("tests/%d.a", 12), "tests/12.a");
        assert_eq!(fill_pattern("t/%03d%%", 7), "t/007%");
        // A width no path needs is capped rather than allocated.
        assert_eq!(fill_pattern("t/%01000000000d", 7).len(), 2 + 32);
    }

    #[test]
    fn broken_xml_is_an_error() {
        let plan = analyze(&input(&[("problem.xml", "<problem")]));
        assert_eq!(
            plan.notes[0].key,
            "problem-importers.note.invalidDescriptor"
        );
    }
}
