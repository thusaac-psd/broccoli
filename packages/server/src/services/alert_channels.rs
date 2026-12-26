//! Pushing the staff alerts to chat group bots (WeCom group robots), so a
//! venue hears of them on its phones, with no Broccoli page open.
//!
//! Each channel (`alert_channel`) takes the alerts of the topics it is set
//! to (`AlertTopic`): an operators' group the system alerts, the judges' and
//! setters' group the questions. One account is usually shared by everyone
//! at a venue, so alerts go to groups, not to people.
//!
//! Every server checks the alerts every [`CHECK_EVERY`] ([`run`]), but only
//! one check counts in each [`CHECK_GAP`]: the check claims the one
//! `alert_delivery` row by moving its `checked_at` on (by the database
//! clock), and a server that finds it claimed recently does nothing. The
//! row remembers the alerts the last check saw, so a channel is told of an
//! alert once, when it is news (`ops_alerts::news`): raised, turned
//! critical, or with something sent since.
//!
//! A message carries what arrived: each question that began to wait (asked,
//! or followed up after an answer) with its asker, problem and text, and
//! each new technical report with its text, up to [`ITEMS_SHOWN`] of each,
//! linked to where staff answer them. The group therefore sees what the
//! contestants wrote, so it is for staff only.
//!
//! A push that fails (a closed lab network with no route to the bot's host,
//! a revoked key) is logged and not retried: the alerts still show in the
//! app, and the next news is pushed afresh.

use std::collections::HashMap;
use std::time::Duration;

use sea_orm::{ConnectionTrait, DbBackend, DbErr, EntityTrait, Statement, TransactionTrait};
use serde::Serialize;
use tracing::{error, warn};

use crate::entity::{alert_channel, contest};
use crate::error::AppError;
use crate::models::system::{AlertKind, AlertSeverity, OpsAlert};
use crate::services::client_issues::{self, NewReport};
use crate::services::ops_alerts::{Seen, news};
use crate::services::waiting_questions::{self, Arrived};
use crate::state::AppState;

/// How often a server checks the alerts.
pub const CHECK_EVERY: Duration = Duration::from_secs(20);
/// Seconds within which a check another server made stands for this one.
pub const CHECK_GAP: i64 = 15;
/// How long a push may take.
const PUSH_TIMEOUT: Duration = Duration::from_secs(10);
/// Questions, and reports, a message shows in full; the rest it counts.
pub const ITEMS_SHOWN: usize = 5;
/// Characters of a question or report a message shows.
const TEXT_SHOWN: usize = 150;
/// Seconds the oldest question must have waited before a message says how
/// long: a question that arrived seconds ago has not waited, and saying so
/// under every new question is noise.
const WAIT_SHOWN_SECS: f64 = 60.0;
/// Bytes WeCom takes in a markdown message.
const CONTENT_MAX: usize = 4096;

/// Checks the alerts every [`CHECK_EVERY`] and pushes the news, for as long
/// as the server runs.
pub async fn run(state: AppState) {
    let client = match reqwest::Client::builder().timeout(PUSH_TIMEOUT).build() {
        Ok(client) => client,
        Err(error) => {
            error!(%error, "Cannot build the HTTP client; alert channels stay silent");
            return;
        }
    };
    let mut every = tokio::time::interval(CHECK_EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        if let Err(error) = check(&state, &client).await {
            warn!(error = ?error, "Checking the alerts for the alert channels failed");
        }
    }
}

/// One check: when this server's counts, the news since the last one,
/// pushed to the channels that take it.
async fn check(state: &AppState, client: &reqwest::Client) -> Result<(), AppError> {
    let channels = alert_channel::Entity::find().all(&state.db).await?;
    if channels.is_empty() {
        return Ok(());
    }
    let txn = state.db.begin().await?;
    let claimed = txn
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "UPDATE alert_delivery SET checked_at = NOW() \
                 WHERE id = 1 AND checked_at <= NOW() - interval '{CHECK_GAP} seconds' \
                 RETURNING sent"
            ),
        ))
        .await?;
    let Some(row) = claimed else {
        return Ok(());
    };
    let sent: serde_json::Value = row.try_get("", "sent")?;
    let before: Vec<Seen> = match serde_json::from_value(sent) {
        Ok(before) => before,
        Err(error) => {
            // What the last check saw is lost: every alert standing now is
            // pushed again, which tells a channel too much, never too little.
            error!(%error, "The alert channels' last check does not read; pushing every alert");
            Vec::new()
        }
    };
    let alerts = crate::handlers::system::read_overview(state).await?.alerts;
    let seen: Vec<Seen> = alerts.iter().map(Seen::from).collect();
    txn.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE alert_delivery SET sent = $1 WHERE id = 1",
        [serde_json::to_value(&seen)
            .map_err(|e| AppError::Internal(e.to_string()))?
            .into()],
    ))
    .await?;
    txn.commit().await?;

    let fresh = news(&before, &alerts);
    if fresh.is_empty() {
        return Ok(());
    }
    let arrived = arrived(state, &before, &fresh).await?;
    let mut contests = contest_titles(&state.db, &fresh).await?;
    contests.extend(contest_titles_of(&state.db, arrived.contest_ids()).await?);
    for channel in &channels {
        let mine: Vec<&OpsAlert> = fresh
            .iter()
            .copied()
            .filter(|a| takes(channel, a))
            .collect();
        if mine.is_empty() {
            continue;
        }
        let texts = texts_for(state, &channel.locale);
        let site = link_base(state, channel);
        let body = markdown(&texts, &mine, &contests, &arrived, site.as_deref());
        if let Err(error) = push(client, &channel.webhook_url, &body).await {
            warn!(channel = %channel.name, %error, "Pushing alerts to a channel failed");
        }
    }
    Ok(())
}

/// What arrived under the news: the questions that began to wait and the
/// reports sent since the last check told of them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Arrivals {
    pub questions: Vec<Arrived>,
    pub reports: Vec<NewReport>,
}

impl Arrivals {
    fn contest_ids(&self) -> Vec<i32> {
        self.questions
            .iter()
            .map(|q| q.contest_id)
            .chain(self.reports.iter().filter_map(|r| r.contest_id))
            .collect()
    }
}

/// The questions and reports that arrived under `fresh`'s alerts since
/// `before` saw them: everything standing when an alert is new.
async fn arrived(
    state: &AppState,
    before: &[Seen],
    fresh: &[&OpsAlert],
) -> Result<Arrivals, DbErr> {
    let after = |kind: AlertKind| {
        before
            .iter()
            .find(|s| s.kind == kind)
            .and_then(|s| s.newest_at)
    };
    let has = |kind: AlertKind| fresh.iter().any(|a| a.kind == kind);
    let mut out = Arrivals::default();
    if has(AlertKind::QuestionsWaiting) {
        out.questions = waiting_questions::arrived(
            &state.db,
            state.clock.now(),
            after(AlertKind::QuestionsWaiting),
        )
        .await?;
    }
    if has(AlertKind::TechnicalReports) {
        out.reports =
            client_issues::reports_after(&state.db, after(AlertKind::TechnicalReports)).await?;
    }
    Ok(out)
}

/// The base of `channel`'s links: `server.public_base_url`, else the
/// address its admins reached the app at.
fn link_base(state: &AppState, channel: &alert_channel::Model) -> Option<String> {
    state
        .config
        .server
        .public_base_url
        .as_deref()
        .or(channel.site_url.as_deref())
        .map(|base| base.trim().trim_end_matches('/').to_string())
        .filter(|base| !base.is_empty())
}

/// Whether `channel` takes `alert`'s topic.
fn takes(channel: &alert_channel::Model, alert: &OpsAlert) -> bool {
    use crate::models::system::AlertTopic;
    match alert.topic {
        AlertTopic::System => channel.system_alerts,
        AlertTopic::Questions => channel.question_alerts,
    }
}

async fn contest_titles<C: ConnectionTrait>(
    db: &C,
    alerts: &[&OpsAlert],
) -> Result<HashMap<i32, String>, DbErr> {
    contest_titles_of(db, alerts.iter().filter_map(|a| a.contest_id).collect()).await
}

async fn contest_titles_of<C: ConnectionTrait>(
    db: &C,
    ids: Vec<i32>,
) -> Result<HashMap<i32, String>, DbErr> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    use sea_orm::{ColumnTrait, QueryFilter};
    Ok(contest::Entity::find()
        .filter(contest::Column::Id.is_in(ids))
        .all(db)
        .await?
        .into_iter()
        .map(|c| (c.id, c.title))
        .collect())
}

/// The served texts of `locale`, as a lookup.
fn texts_for(state: &AppState, locale: &str) -> impl Fn(&str) -> Option<String> + use<> {
    let map = state.plugins.get_i18n_registry().get_translations(locale);
    move |key| map.as_ref().and_then(|m| m.get(key).cloned())
}

/// The message for `alerts`, in WeCom's markdown: each alert's title (in
/// red when critical), its contest when it names one, and its hint in grey;
/// under the questions and reports alerts, what arrived: the text itself as
/// a quote, the only quote in the message, over who sent it, each linked
/// from `site` when it is known. The questions alert says how long the
/// oldest has waited only once that is worth saying (`WAIT_SHOWN_SECS`).
pub fn markdown(
    texts: &dyn Fn(&str) -> Option<String>,
    alerts: &[&OpsAlert],
    contests: &HashMap<i32, String>,
    arrived: &Arrivals,
    site: Option<&str>,
) -> String {
    let mut out = String::new();
    for alert in alerts {
        let kind = kind_name(alert);
        let mut params: Vec<(&str, String)> = vec![("count", alert.count.unwrap_or(0).to_string())];
        params.push(("duration", duration(texts, alert.seconds.unwrap_or(0.0))));
        let text = |key: String| {
            let template = texts(&key).unwrap_or(key);
            format_message(&template, &params)
        };
        let title = text(format!("ops.alert.{kind}.title"));
        let color = match alert.severity {
            AlertSeverity::Critical => "warning",
            AlertSeverity::Warning => "comment",
        };
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("**<font color=\"{color}\">{title}</font>**\n"));
        if let Some(contest) = alert.contest_id.and_then(|id| contests.get(&id)) {
            out.push_str(&format!("{contest}\n"));
        }
        let waited = alert.seconds.unwrap_or(0.0);
        if alert.kind != AlertKind::QuestionsWaiting || waited >= WAIT_SHOWN_SECS {
            out.push_str(&format!(
                "<font color=\"comment\">{}</font>\n",
                text(format!("ops.alert.{kind}.hint"))
            ));
        }
        match alert.kind {
            AlertKind::QuestionsWaiting => {
                questions(&mut out, texts, alert, &arrived.questions, contests, site);
            }
            AlertKind::TechnicalReports => {
                reports(&mut out, texts, &arrived.reports, contests, site);
            }
            _ => {}
        }
    }
    fit(out)
}

fn questions(
    out: &mut String,
    texts: &dyn Fn(&str) -> Option<String>,
    alert: &OpsAlert,
    arrived: &[Arrived],
    contests: &HashMap<i32, String>,
    site: Option<&str>,
) {
    let say = |key: &str| texts(key).unwrap_or_else(|| key.to_string());
    for q in arrived.iter().take(ITEMS_SHOWN) {
        let mut about = vec![format!("**{}**", plain(&who(&q.username, &q.display_name)))];
        // The alert names the contest when all its questions are in one.
        if alert.contest_id.is_none()
            && let Some(contest) = contests.get(&q.contest_id)
        {
            about.push(plain(contest));
        }
        about.push(match (&q.problem_label, &q.problem_title) {
            (Some(label), Some(title)) => plain(&format!("{label}. {title}")),
            (None, Some(title)) => plain(title),
            _ => say("ops.channels.push.general"),
        });
        if q.follow_up {
            about.push(say("ops.channels.push.followUp"));
        }
        if let Some(site) = site {
            about.push(format!(
                "[{}]({site}/contests/{}/qa?id={})",
                say("ops.channels.push.answer"),
                q.contest_id,
                q.id
            ));
        }
        out.push_str(&format!("\n> {}\n{}\n", shown(&q.text), about.join(" · ")));
    }
    more(out, texts, arrived.len());
}

fn reports(
    out: &mut String,
    texts: &dyn Fn(&str) -> Option<String>,
    arrived: &[NewReport],
    contests: &HashMap<i32, String>,
    site: Option<&str>,
) {
    for r in arrived.iter().take(ITEMS_SHOWN) {
        let mut about = vec![format!("**{}**", plain(&who(&r.username, &r.display_name)))];
        if let Some(contest) = r.contest_id.and_then(|id| contests.get(&id)) {
            about.push(plain(contest));
        }
        out.push_str(&format!(
            "\n> {}\n{}\n",
            shown(&r.summary),
            about.join(" · ")
        ));
    }
    if !arrived.is_empty()
        && let Some(site) = site
    {
        let label = texts("ops.channels.push.viewReports")
            .unwrap_or_else(|| "ops.channels.push.viewReports".into());
        // The filters the app's own alert opens (`features/ops/alerts.ts`).
        out.push_str(&format!(
            "[{label}]({site}/admin/system?tab=issues&kind=report&open=1&window=1440)\n"
        ));
    }
    more(out, texts, arrived.len());
}

/// The count of what arrived beyond the [`ITEMS_SHOWN`] shown.
fn more(out: &mut String, texts: &dyn Fn(&str) -> Option<String>, total: usize) {
    if total > ITEMS_SHOWN {
        let template =
            texts("ops.channels.push.more").unwrap_or_else(|| "ops.channels.push.more".into());
        let rest = (total - ITEMS_SHOWN).to_string();
        out.push_str(&format!(
            "\n{}\n",
            format_message(&template, &[("count", rest)])
        ));
    }
}

/// A user as staff know them: the display name, and the username when it
/// differs.
fn who(username: &str, display_name: &str) -> String {
    if display_name.trim().is_empty() || display_name == username {
        username.to_string()
    } else {
        format!("{display_name} ({username})")
    }
}

/// `text` on one line with WeCom's markup characters made inert.
fn plain(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .map(|c| match c {
            '<' => '‹',
            '>' => '›',
            '[' => '［',
            ']' => '］',
            '*' => '＊',
            '`' => '｀',
            c => c,
        })
        .collect()
}

/// What a contestant wrote, on one line and cut to [`TEXT_SHOWN`]
/// characters.
fn shown(text: &str) -> String {
    let line = plain(text);
    if line.chars().count() <= TEXT_SHOWN {
        line
    } else {
        let cut: String = line.chars().take(TEXT_SHOWN).collect();
        format!("{}…", cut.trim_end())
    }
}

/// `content` within [`CONTENT_MAX`] bytes, cut at a line where it must be.
fn fit(content: String) -> String {
    if content.len() <= CONTENT_MAX {
        return content;
    }
    let mut end = CONTENT_MAX - "…".len();
    while !content.is_char_boundary(end) {
        end -= 1;
    }
    let head = &content[..end];
    let head = head.rfind('\n').map_or(head, |i| &head[..=i]);
    format!("{head}…")
}

/// `kind`'s name in the packs' `ops.alert.<kind>` keys: its wire name.
fn kind_name(alert: &OpsAlert) -> String {
    match serde_json::to_value(alert.kind) {
        Ok(serde_json::Value::String(name)) => name,
        other => {
            error!(kind = ?alert.kind, ?other, "An alert kind has no name");
            format!("{:?}", alert.kind)
        }
    }
}

/// `seconds` as the packs' `ops.duration.*` say it.
fn duration(texts: &dyn Fn(&str) -> Option<String>, seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    let (key, params) = if s < 60 {
        ("ops.duration.seconds", vec![("seconds", s.to_string())])
    } else if s < 3600 {
        (
            "ops.duration.minutes",
            vec![
                ("minutes", (s / 60).to_string()),
                ("seconds", (s % 60).to_string()),
            ],
        )
    } else {
        (
            "ops.duration.hours",
            vec![
                ("hours", (s / 3600).to_string()),
                ("minutes", ((s % 3600) / 60).to_string()),
            ],
        )
    };
    let template = texts(key).unwrap_or_else(|| key.to_string());
    format_message(&template, &params)
}

/// `template` with its arguments filled in: the part of the ICU message
/// format the packs' alert texts use, `{name}` and
/// `{name, plural, =N {…} one {…} other {…}}` with `#` for the number.
pub fn format_message(template: &str, params: &[(&str, String)]) -> String {
    let value = |name: &str| {
        params
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    };
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let Some(len) = balanced(&rest[open..]) else {
            out.push_str(&rest[open..]);
            return out;
        };
        let inner = &rest[open + 1..open + len - 1];
        out.push_str(&argument(inner, &value));
        rest = &rest[open + len..];
    }
    out.push_str(rest);
    out
}

/// The length of the `{…}` group `s` starts with, braces balanced.
fn balanced(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn argument<'a>(inner: &str, value: &impl Fn(&str) -> Option<&'a str>) -> String {
    let mut parts = inner.splitn(3, ',');
    let name = parts.next().unwrap_or("").trim();
    let given = value(name).unwrap_or("");
    match (parts.next().map(str::trim), parts.next()) {
        (Some("plural"), Some(cases)) => {
            let n: i64 = given.parse().unwrap_or(0);
            let chosen = plural_case(cases, n);
            format_message(&chosen.replace('#', given), &[])
        }
        _ => given.to_string(),
    }
}

/// The text of the case of `cases` (`=N {…} one {…} other {…}`) for `n`.
fn plural_case(cases: &str, n: i64) -> String {
    let mut found: HashMap<String, String> = HashMap::new();
    let mut rest = cases.trim_start();
    while let Some(open) = rest.find('{') {
        let selector = rest[..open].trim().to_string();
        let Some(len) = balanced(&rest[open..]) else {
            break;
        };
        found.insert(selector, rest[open + 1..open + len - 1].to_string());
        rest = rest[open + len..].trim_start();
    }
    found
        .remove(&format!("={n}"))
        .or_else(|| (n == 1).then(|| found.remove("one")).flatten())
        .or_else(|| found.remove("other"))
        .unwrap_or_default()
}

#[derive(Serialize)]
struct WecomMarkdown<'a> {
    msgtype: &'static str,
    markdown: WecomContent<'a>,
}

#[derive(Serialize)]
struct WecomContent<'a> {
    content: &'a str,
}

/// Posts `content` to a WeCom group bot's webhook. WeCom answers 200 with
/// its own `errcode`, non-zero on a refusal (a wrong key, a message too
/// long).
pub async fn push(client: &reqwest::Client, webhook: &str, content: &str) -> Result<(), String> {
    let response = client
        .post(webhook)
        .json(&WecomMarkdown {
            msgtype: "markdown",
            markdown: WecomContent { content },
        })
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    let body: serde_json::Value = response
        .json()
        .await
        .map_err(|e| e.without_url().to_string())?;
    match body.get("errcode").and_then(serde_json::Value::as_i64) {
        Some(0) => Ok(()),
        Some(code) => Err(format!(
            "errcode {code}: {}",
            body.get("errmsg").and_then(|m| m.as_str()).unwrap_or("")
        )),
        None => Err("not a group bot's answer".into()),
    }
}

/// `url` with its secret hidden: the scheme and host, and the last four
/// characters of the rest.
pub fn masked(url: &str) -> String {
    let (head, tail) = match url.find("://") {
        Some(i) => {
            let after = &url[i + 3..];
            let host_end = after.find(['/', '?']).map_or(url.len(), |j| i + 3 + j);
            (&url[..host_end], &url[host_end..])
        }
        None => ("", url),
    };
    let chars: Vec<char> = tail.chars().collect();
    let shown: String = chars[chars.len().saturating_sub(4)..].iter().collect();
    format!("{head}/…{shown}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::system::{AlertKind, AlertTopic};

    #[test]
    fn messages_fill_names_and_plurals() {
        let p = |n: u64| vec![("count", n.to_string())];
        let en = "{count, plural, one {# worker} other {# workers}} offline";
        assert_eq!(format_message(en, &p(1)), "1 worker offline");
        assert_eq!(format_message(en, &p(3)), "3 workers offline");
        assert_eq!(
            format_message("{count, plural, =0 {none} other {# left}}", &p(0)),
            "none"
        );
        assert_eq!(
            format_message("{count} 台评测机离线", &p(2)),
            "2 台评测机离线"
        );
        assert_eq!(format_message("no arguments", &[]), "no arguments");
        assert_eq!(format_message("broken {", &[]), "broken {");
    }

    #[test]
    fn a_message_names_each_alert_its_contest_and_marks_the_critical() {
        let texts = |key: &str| {
            match key {
                "ops.alert.questions_waiting.title" => Some("{count} 条答疑待回复"),
                "ops.alert.questions_waiting.hint" => Some("最久的已等待 {duration}。"),
                "ops.duration.minutes" => Some("{minutes} 分 {seconds} 秒"),
                _ => None,
            }
            .map(str::to_owned)
        };
        let alert = OpsAlert {
            kind: AlertKind::QuestionsWaiting,
            topic: AlertTopic::Questions,
            severity: AlertSeverity::Critical,
            count: Some(3),
            seconds: Some(905.0),
            newest_at: None,
            contest_id: Some(9),
        };
        let contests = HashMap::from([(9, "省选模拟赛".to_string())]);
        assert_eq!(
            markdown(&texts, &[&alert], &contests, &Arrivals::default(), None),
            "**<font color=\"warning\">3 条答疑待回复</font>**\n省选模拟赛\n\
             <font color=\"comment\">最久的已等待 15 分 5 秒。</font>\n"
        );
    }

    fn at(secs: i64) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(secs, 0).unwrap()
    }

    fn question(id: i32, text: &str) -> Arrived {
        Arrived {
            id,
            contest_id: 9,
            since: at(100),
            follow_up: false,
            text: text.to_string(),
            username: "s001".into(),
            display_name: "张三".into(),
            problem_label: Some("A".into()),
            problem_title: Some("两数之和".into()),
        }
    }

    #[test]
    fn a_message_shows_what_arrived_and_links_to_it() {
        let texts = |key: &str| {
            match key {
                "ops.alert.questions_waiting.title" => Some("{count} 条答疑待回复"),
                "ops.alert.questions_waiting.hint" => Some("请回复。"),
                "ops.alert.technical_reports.title" => Some("{count} 个选手问题"),
                "ops.alert.technical_reports.hint" => Some("请查看。"),
                "ops.channels.push.answer" => Some("回复"),
                "ops.channels.push.followUp" => Some("追问"),
                "ops.channels.push.general" => Some("通用问题"),
                "ops.channels.push.viewReports" => Some("查看选手问题"),
                "ops.channels.push.more" => Some("还有 {count} 条"),
                _ => None,
            }
            .map(str::to_owned)
        };
        let alert = |kind, topic, contest_id| OpsAlert {
            kind,
            topic,
            severity: AlertSeverity::Warning,
            count: Some(2),
            seconds: Some(30.0),
            newest_at: None,
            contest_id,
        };
        let questions = alert(AlertKind::QuestionsWaiting, AlertTopic::Questions, Some(9));
        let reports = alert(AlertKind::TechnicalReports, AlertTopic::System, None);
        let mut follow_up = question(12, "还是不对\n<b>为什么</b>");
        follow_up.follow_up = true;
        follow_up.problem_label = None;
        follow_up.problem_title = None;
        follow_up.display_name = "s001".into();
        let arrived = Arrivals {
            questions: vec![question(13, "数据范围是多少？"), follow_up],
            reports: vec![NewReport {
                id: 4,
                summary: "提交按钮没反应".into(),
                contest_id: Some(9),
                last_at: at(90),
                username: "s002".into(),
                display_name: "李四".into(),
            }],
        };
        let contests = HashMap::from([(9, "省选模拟赛".to_string())]);
        assert_eq!(
            markdown(
                &texts,
                &[&questions, &reports],
                &contests,
                &arrived,
                Some("https://oj.example.org")
            ),
            // The questions arrived 30 seconds ago: no line on how long
            // they have waited.
            "**<font color=\"comment\">2 条答疑待回复</font>**\n省选模拟赛\n\
             \n> 数据范围是多少？\n\
             **张三 (s001)** · A. 两数之和 · \
             [回复](https://oj.example.org/contests/9/qa?id=13)\n\
             \n> 还是不对 ‹b›为什么‹/b›\n\
             **s001** · 通用问题 · 追问 · \
             [回复](https://oj.example.org/contests/9/qa?id=12)\n\
             \n**<font color=\"comment\">2 个选手问题</font>**\n\
             <font color=\"comment\">请查看。</font>\n\
             \n> 提交按钮没反应\n\
             **李四 (s002)** · 省选模拟赛\n\
             [查看选手问题](https://oj.example.org/admin/system?tab=issues&kind=report&open=1&window=1440)\n"
        );

        // With no address known there are no links; past the few shown,
        // the rest are counted; a long text is cut.
        let many = Arrivals {
            questions: (0..ITEMS_SHOWN as i32 + 2)
                .map(|i| question(i, &"长".repeat(200)))
                .collect(),
            reports: vec![],
        };
        let body = markdown(&texts, &[&questions], &contests, &many, None);
        assert!(!body.contains("]("));
        assert!(body.ends_with("\n还有 2 条\n"));
        assert!(body.contains(&format!("> {}…\n", "长".repeat(TEXT_SHOWN))));
    }

    #[test]
    fn a_message_fits_what_wecom_takes() {
        let long = "一二三四五六七八九十\n".repeat(200);
        let fitted = fit(long.clone());
        assert!(fitted.len() <= CONTENT_MAX);
        assert!(fitted.ends_with("\n…"));
        assert_eq!(fit("short\n".into()), "short\n");
    }

    #[test]
    fn a_webhook_shows_its_host_and_hides_its_key() {
        assert_eq!(
            masked("https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=abcd-1234-wxyz"),
            "https://qyapi.weixin.qq.com/…wxyz"
        );
        assert_eq!(masked("ab"), "/…ab");
    }
}
