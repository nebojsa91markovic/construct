//! The labels of the sessions, made by the agent itself.
//!
//! Every few minutes [`Labeller::pass`] takes the sessions of the person that have no label yet,
//! asks the model about each one on its own (one call at a time, a plain chat completion with no
//! tools), and keeps the answer in `labels.json` of the workspace, which the feed reads next to
//! the `findings.json` of the setup. A session the setup labelled is not asked again, and nor is
//! one the model has answered for: a session is labelled once, as it was when it had been quiet
//! for [`QUIET_MINUTES`], and a later turn does not ask again. When the list of activities or the
//! rules of the labels change ([`LIST_VERSION`]), the labels of the last [`DAYS`] days, the setup's
//! too, are dropped once, and the passes make them again.
//!
//! The instruction is the one the setup gives for the labels; the session is an excerpt of the
//! person's own turns ([`crate::session_files::excerpt`]). A session that ran unattended, with no
//! turn a person wrote, is never sent, nor one that is still being written. The collection
//! switches of Settings are the off switch: a source that is off is not read. The text of a
//! session is in no log line.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use connectors::{Author, Record, Role, compare_times};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::feed::{FINDINGS_FILE, Feed};
use super::tasks::{self, Task, Tasks};
use crate::chat::setup::LABELLING;
use crate::dashboard_document::MAX_BYTES;
use crate::records::FileSink;
use crate::settings::{Settings, TOOLS};
use crate::workspace::{Error, Workspace};

/// The file of the labels in the workspace.
pub const LABELS_FILE: &str = "labels.json";
/// The most sessions one pass asks about, so a first run over a week does not hold the model.
pub const PER_PASS: usize = 40;
/// The most characters of a session sent to the model.
pub const MAX_SESSION: usize = 12_000;
/// Refusals in a row that end a pass without charging any session.
const MAX_REFUSED_IN_A_ROW: usize = 3;
/// Unreadable answers a session gets before it is left alone until the agent starts again.
pub const MAX_FAILURES: u32 = 3;

/// How far back the sessions are taken, in days.
pub const DAYS: i64 = 30;
/// The version of the list of activities and the rules the labels follow. Change it when they
/// change: the labels of the last [`DAYS`] days are then made again. A file of the labels with no
/// version was made under the first.
pub const LIST_VERSION: u64 = 2;
/// How long a session is quiet before it is labelled, so it is not labelled half done.
const QUIET_MINUTES: i64 = 10;
/// How often a pass runs.
const EVERY: Duration = Duration::from_mins(5);

/// What came of a call for a label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The text of the model's answer.
    Text(String),
    /// The model refused this session: a request it will not take (too long, filtered) or an
    /// answer with no text. Another try gives the same.
    Refused,
    /// There is no answer for any session now: the model is not set up, rejects the key, is
    /// unreachable or is overloaded.
    Unavailable,
}

/// What answers a plain chat completion: the model of the person, whatever the harness.
#[async_trait]
pub trait Ask: Send + Sync {
    async fn ask(&self, system: &str, user: &str) -> Answer;
}

/// The body of the request for a label: a chat completion with no tools. The gateway sets the
/// model of the person, whatever `model` says.
#[must_use]
pub fn request_body(model: &str, system: &str, user: &str) -> Value {
    json!({
        "model": model,
        "temperature": 0,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user },
        ],
    })
}

/// The text of the first choice of a chat completion.
#[must_use]
pub fn reply_text(reply: &Value) -> Option<&str> {
    reply.pointer("/choices/0/message/content")?.as_str()
}

#[async_trait]
impl Ask for crate::model::ModelGateway {
    async fn ask(&self, system: &str, user: &str) -> Answer {
        use http::{Method, Request};
        use oagw_sdk::{Body, ServiceGatewayClientV1};
        let body = request_body(crate::model::UPSTREAM_ALIAS, system, user);
        let Ok(request) = Request::builder()
            .method(Method::POST)
            .uri(format!("/{}", crate::model::UPSTREAM_ALIAS))
            .header("content-type", "application/json")
            .body(Body::Bytes(body.to_string().into()))
        else {
            return Answer::Unavailable;
        };
        let Ok(response) = self
            .proxy_request(toolkit_security::SecurityContext::anonymous(), request)
            .await
        else {
            return Answer::Unavailable;
        };
        let status = response.status();
        if status.is_success() {
            let Ok(bytes) = response.into_body().into_bytes().await else {
                return Answer::Unavailable;
            };
            // A body that is not JSON is not a model's answer: the address is wrong.
            let Ok(reply) = serde_json::from_slice::<Value>(&bytes) else {
                return Answer::Unavailable;
            };
            return reply_text(&reply)
                .map_or(Answer::Refused, |text| Answer::Text(text.to_owned()));
        }
        // A request the model will not take (too long, filtered) is this session's. The key, the
        // quota, the address and the server's health are every session's. A wrong model name is a
        // 400 too, which the pass tells by the same refusal coming session after session.
        if matches!(status.as_u16(), 400 | 413 | 422) {
            Answer::Refused
        } else {
            Answer::Unavailable
        }
    }
}

/// The agent's own gateway to the model of the person: My model, or Claude Code when that is the
/// harness. `None` when the HTTP client cannot be built.
#[must_use]
pub fn gateway(
    settings: &Settings,
    state: &crate::model::ModelState,
) -> Option<crate::model::ModelGateway> {
    crate::model::ModelGateway::new(settings.clone(), state.clone())
        .ok()
        .map(crate::model::ModelGateway::with_data_claude)
}

/// The system text: the instruction of the setup for the labels and the common list, as the
/// evaluation (`tests/activity_eval.rs`) gives them to the model.
#[must_use]
pub fn system_text() -> String {
    format!(
        "You label the sessions of a person's work. {LABELLING}\nThe file `activities.json` is:\n{}\n\
         The session below is what the history file holds, in short. Give the `tasks` for it.",
        super::common::TEXT
    )
}

/// The user text: the session and the way to answer.
#[must_use]
pub fn user_text(session: &str) -> String {
    format!(
        "{session}\n\nAnswer with only the JSON array that is the `tasks` of this session, and \
         nothing else."
    )
}

/// The tasks in the answer of the model for the session of `tool` and `id`, or `None` when the
/// answer holds no JSON array. A task is the model's, checked as the setup's are; the tool and the
/// session are set here, never read from the answer.
#[must_use]
pub fn read_answer(text: &str, tool: &str, id: &str) -> Option<Vec<Task>> {
    let start = text.find('[')?;
    let end = text.rfind(']')? + 1;
    let Value::Array(entries) = serde_json::from_str::<Value>(text.get(start..end)?).ok()? else {
        return None;
    };
    let entries: Vec<Value> = entries
        .into_iter()
        .filter_map(|entry| match entry {
            Value::Object(mut map) => {
                map.insert("tool".into(), tool.into());
                map.insert("session".into(), id.into());
                Some(Value::Object(map))
            }
            _ => None,
        })
        .collect();
    let found: Vec<Task> = tasks::parse(&json!({ "tasks": entries }))
        .into_values()
        .flatten()
        .collect();
    Some(found)
}

/// Whether the person wrote nothing in the session: it ran unattended, or has no turn of theirs.
fn unattended(records: &[Record]) -> bool {
    let mut users = records.iter().filter_map(|r| match r {
        Record::Turn(t) if t.role == Role::User => Some(t.author),
        _ => None,
    });
    !users.any(|author| author != Author::Unattended)
}

/// The time `back` before `now`, as the records write it.
fn before(now: OffsetDateTime, back: time::Duration) -> Option<String> {
    now.checked_sub(back)?
        .to_offset(time::UtcOffset::UTC)
        .format(&Rfc3339)
        .ok()
}

type Key = (String, String);

/// What `labels.json` holds: the tasks, and for every session the model has answered for the time
/// of its last record, so the oldest can be dropped when the file is too long.
#[derive(Default)]
struct State {
    tasks: Tasks,
    answered: BTreeMap<Key, String>,
    /// The [`LIST_VERSION`] the labels were made under.
    list: u64,
}

impl State {
    fn parse(text: &str) -> Self {
        let root: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        let answered = root
            .get("sessions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|e| {
                Some((
                    (
                        e.get("tool")?.as_str()?.to_owned(),
                        e.get("session")?.as_str()?.to_owned(),
                    ),
                    e.get("last")?.as_str()?.to_owned(),
                ))
            })
            .collect();
        Self {
            tasks: tasks::parse(&root),
            answered,
            list: root.get("list").and_then(Value::as_u64).unwrap_or(1),
        }
    }

    /// The text of the file. When it would be over `max` bytes, the sessions whose last record
    /// is oldest are left out until it fits, except `keep`, the one just answered for: that
    /// answer is not refused, whatever its last record.
    fn text(&self, max: usize, keep: Option<&Key>) -> String {
        let mut order: Vec<&Key> = self
            .answered
            .keys()
            .filter(|key| Some(*key) != keep)
            .collect();
        order.sort_by(|a, b| compare_times(&self.answered[*a], &self.answered[*b]));
        let mut dropped = 0;
        loop {
            let gone: BTreeSet<&Key> = order[..dropped].iter().copied().collect();
            let entries: Vec<Value> = self
                .tasks
                .iter()
                .filter(|(key, _)| !gone.contains(key))
                .flat_map(|((tool, session), list)| {
                    list.iter().map(move |t| {
                        json!({ "tool": tool, "session": session, "name": t.name,
                                "product": t.product, "activity": t.activity,
                                "unclear": t.unclear })
                    })
                })
                .collect();
            let sessions: Vec<Value> = self
                .answered
                .iter()
                .filter(|(key, _)| !gone.contains(key))
                .map(|((tool, session), last)| {
                    json!({ "tool": tool, "session": session, "last": last })
                })
                .collect();
            let text =
                json!({ "list": self.list, "tasks": entries, "sessions": sessions }).to_string();
            if text.len() <= max || dropped >= order.len() {
                return text;
            }
            // A tenth of what is left at a time, so a file far over the limit is not rebuilt for
            // each session.
            dropped += (order.len() - dropped).div_ceil(10);
        }
    }
}

/// What a pass did, as counts only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Sessions the model labelled.
    pub labelled: usize,
    /// Sessions the model answered for with no task.
    pub empty: usize,
    /// Sessions that ran unattended and were not sent.
    pub skipped: usize,
    /// Answers that held no task list.
    pub unreadable: usize,
    /// Sessions the model refused.
    pub refused: usize,
    /// Calls with no answer at all: the model is not set up, or unreachable.
    pub unanswered: usize,
}

/// The sessions of the person, labelled by the model one at a time.
pub struct Labeller {
    workspace: Arc<Workspace>,
    sink: FileSink,
    settings: Settings,
    model: Arc<dyn Ask>,
    feed: Option<Feed>,
    /// The most bytes the file of the labels may hold.
    max_bytes: usize,
    /// Sessions left alone until the agent starts again: unattended, or refused or answered with
    /// no task list [`MAX_FAILURES`] times.
    left: BTreeSet<Key>,
    failures: BTreeMap<Key, u32>,
    /// The sessions answered for since the agent started, also those the file had to drop, so a
    /// full file does not make the same sessions be asked about again.
    answered: BTreeSet<Key>,
}

impl Labeller {
    #[must_use]
    pub fn new(
        workspace: Arc<Workspace>,
        sink: FileSink,
        settings: Settings,
        model: Arc<dyn Ask>,
    ) -> Self {
        Self {
            workspace,
            sink,
            settings,
            model,
            feed: None,
            max_bytes: usize::try_from(MAX_BYTES).unwrap_or(usize::MAX),
            left: BTreeSet::new(),
            failures: BTreeMap::new(),
            answered: BTreeSet::new(),
        }
    }

    /// Tells `feed` when the labels change, so the Time tracker shows them at once.
    #[must_use]
    pub fn with_feed(mut self, feed: Feed) -> Self {
        self.feed = Some(feed);
        self
    }

    /// Holds the file of the labels to `bytes`; the default is what the feed reads.
    #[must_use]
    pub fn with_file_limit(mut self, bytes: usize) -> Self {
        self.max_bytes = bytes;
        self
    }

    /// The sessions the setup named in `findings.json`; `None` when the file is there and cannot
    /// be read as findings, since then it is not known what the setup labelled.
    fn setup_labelled(&self) -> Option<BTreeSet<Key>> {
        match self.workspace.read_whole(FINDINGS_FILE, MAX_BYTES) {
            Ok(text) => super::findings::Findings::try_parse(&text)
                .map(|found| found.tasks().keys().cloned().collect()),
            Err(Error::NotFound) => Some(BTreeSet::new()),
            Err(_) => None,
        }
    }

    fn save(&self, state: &State, keep: &Key) -> bool {
        if self
            .workspace
            .write(LABELS_FILE, &state.text(self.max_bytes, Some(keep)))
            .is_err()
        {
            return false;
        }
        if let Some(feed) = &self.feed {
            feed.findings_changed();
        }
        true
    }

    /// Counts a session's refusal or unreadable answer, and leaves it alone after
    /// [`MAX_FAILURES`].
    fn failed(&mut self, key: Key) {
        let count = self.failures.entry(key.clone()).or_default();
        *count += 1;
        if *count >= MAX_FAILURES {
            self.left.insert(key);
        }
    }

    /// What `labels.json` holds, or nothing when it is missing or cannot be read; nothing is made
    /// under an earlier list then.
    fn read_state(&self) -> State {
        match self.workspace.read_whole(LABELS_FILE, MAX_BYTES) {
            Ok(text) => State::parse(&text),
            Err(_) => State {
                list: LIST_VERSION,
                ..State::default()
            },
        }
    }

    /// Drops the labels of the sessions of the last [`DAYS`] days that were made under an earlier
    /// [`LIST_VERSION`], from `labels.json` and from the `tasks` of `findings.json`, so the passes
    /// ask about them again. A source that is off keeps its labels, since it is not asked again. Answers the sessions dropped, or `None` when a file could not be
    /// written: the next pass tries again.
    fn relabel(&mut self, state: &mut State, cutoff: &str) -> Option<BTreeSet<Key>> {
        let mut recent = BTreeSet::new();
        for source in TOOLS {
            if !self.settings.collects(source) {
                continue;
            }
            let Ok(listed) = self.sink.list_sessions(source) else {
                continue;
            };
            recent.extend(
                listed
                    .into_iter()
                    .filter(|info| compare_times(&info.last_time, cutoff).is_ge())
                    .map(|info| (source.to_owned(), info.session)),
            );
        }
        if !self.drop_setup_tasks(&recent) {
            return None;
        }
        state.tasks.retain(|key, _| !recent.contains(key));
        state.answered.retain(|key, _| !recent.contains(key));
        self.answered.retain(|key| !recent.contains(key));
        state.list = LIST_VERSION;
        self.workspace
            .write(LABELS_FILE, &state.text(self.max_bytes, None))
            .ok()?;
        if let Some(feed) = &self.feed {
            feed.findings_changed();
        }
        Some(recent)
    }

    /// Takes the tasks of the `sessions` out of `findings.json` and keeps the rest of it as it is;
    /// `false` when the file is there and cannot be read or written.
    fn drop_setup_tasks(&self, sessions: &BTreeSet<Key>) -> bool {
        let text = match self.workspace.read_whole(FINDINGS_FILE, MAX_BYTES) {
            Ok(text) => text,
            Err(Error::NotFound) => return true,
            Err(_) => return false,
        };
        let Ok(mut root) = serde_json::from_str::<Value>(&text) else {
            return false;
        };
        let Some(list) = root.get_mut("tasks").and_then(Value::as_array_mut) else {
            return true;
        };
        let before = list.len();
        list.retain(|task| {
            match (
                task.get("tool").and_then(Value::as_str),
                task.get("session").and_then(Value::as_str),
            ) {
                (Some(tool), Some(session)) => {
                    !sessions.contains(&(tool.to_owned(), session.to_owned()))
                }
                _ => true,
            }
        });
        list.len() == before
            || self
                .workspace
                .write(FINDINGS_FILE, &root.to_string())
                .is_ok()
    }

    /// Whether the session is answered for, or left alone.
    fn is_done(&self, key: &Key) -> bool {
        self.left.contains(key) || self.answered.contains(key)
    }

    /// Keeps the answer for `key` (no tasks when `found` is empty) and saves the file; `false`
    /// when it could not be saved.
    fn record(&mut self, state: &mut State, key: &Key, last: &str, found: Vec<Task>) -> bool {
        if !found.is_empty() {
            state.tasks.insert(key.clone(), found);
        }
        self.answered.insert(key.clone());
        state.answered.insert(key.clone(), last.to_owned());
        let saved = self.save(state, key);
        if !saved {
            // Counts only: the file is the person's and so is the text in it.
            eprintln!("labels: the file of the labels could not be saved");
        }
        saved
    }

    /// Counts a refusal for `key`, charging the session that was unavailable before it too, since
    /// the model answered after it. The same refusal for [`MAX_REFUSED_IN_A_ROW`] sessions in a
    /// row is a request that is wrong for all of them, such as a model name the provider does not
    /// know: the sessions are not charged, and the pass is to end (the result is `true`).
    fn refuse(&mut self, key: Key, unavailable: &mut Option<Key>, refused: &mut Vec<Key>) -> bool {
        if let Some(earlier) = unavailable.take() {
            self.failed(earlier);
        }
        self.failed(key.clone());
        refused.push(key);
        if refused.len() < MAX_REFUSED_IN_A_ROW {
            return false;
        }
        for earlier in refused.iter() {
            self.uncharge(earlier);
        }
        true
    }

    /// Takes back what [`Labeller::failed`] counted for a session.
    fn uncharge(&mut self, key: &Key) {
        if let Some(count) = self.failures.get_mut(key) {
            *count = count.saturating_sub(1);
        }
        if self
            .failures
            .get(key)
            .is_none_or(|count| *count < MAX_FAILURES)
        {
            self.left.remove(key);
        }
    }

    /// Labels the sessions of the last [`DAYS`] days that have no label, at most [`PER_PASS`],
    /// one call after another. When a call has no answer, one more session is tried before the
    /// pass ends: if that one is answered, the model is there and the first was what it cannot
    /// take, so it is charged. A call with no answer for any session (see
    /// [`Answer::Unavailable`]) ends the pass and counts against none, and the next pass asks
    /// again. A refusal, and an answer that holds no task list, count against their session,
    /// which is left alone after [`MAX_FAILURES`] of them and so does not hold back the ones
    /// behind it.
    pub async fn pass(&mut self, now: OffsetDateTime) -> Outcome {
        let mut outcome = Outcome::default();
        let (Some(cutoff), Some(quiet)) = (
            before(now, time::Duration::days(DAYS)),
            before(now, time::Duration::minutes(QUIET_MINUTES)),
        ) else {
            return outcome;
        };
        let Some(mut setup) = self.setup_labelled() else {
            return outcome;
        };
        let mut state = self.read_state();
        if state.list != LIST_VERSION {
            let Some(dropped) = self.relabel(&mut state, &cutoff) else {
                return outcome;
            };
            setup.retain(|key| !dropped.contains(key));
        }
        // What the file holds is remembered too, for it may drop it when it is full.
        self.answered.extend(state.answered.keys().cloned());
        let system = system_text();
        let mut sent = 0;
        let mut refused: Vec<Key> = Vec::new();
        let mut unavailable: Option<Key> = None;
        'sources: for source in TOOLS {
            let Ok(listed) = self.sink.list_sessions(source) else {
                continue;
            };
            for info in listed {
                let key = (source.to_owned(), info.session.clone());
                let in_window = compare_times(&info.last_time, &cutoff).is_ge()
                    && compare_times(&info.last_time, &quiet).is_le();
                if !in_window || setup.contains(&key) || self.is_done(&key) {
                    continue;
                }
                // Looked at before each call, so a switch turned off during a pass takes effect.
                if !self.settings.collects(source) {
                    continue 'sources;
                }
                if sent >= PER_PASS {
                    break 'sources;
                }
                let Ok(records) = self.sink.read_session(source, &info.session) else {
                    continue;
                };
                if unattended(&records) {
                    self.left.insert(key);
                    outcome.skipped += 1;
                    continue;
                }
                let Some(excerpt) =
                    crate::session_files::excerpt(source, &info.session, &records, MAX_SESSION)
                else {
                    continue;
                };
                sent += 1;
                let answer = match self.model.ask(&system, &user_text(&excerpt)).await {
                    Answer::Text(answer) => {
                        refused.clear();
                        if let Some(earlier) = unavailable.take() {
                            self.failed(earlier);
                        }
                        answer
                    }
                    Answer::Refused => {
                        outcome.refused += 1;
                        if self.refuse(key, &mut unavailable, &mut refused) {
                            outcome.unanswered += 1;
                            break 'sources;
                        }
                        continue;
                    }
                    Answer::Unavailable => {
                        if unavailable.take().is_some() {
                            outcome.unanswered += 1;
                            break 'sources;
                        }
                        unavailable = Some(key);
                        continue;
                    }
                };
                let Some(found) = read_answer(&answer, source, &info.session) else {
                    outcome.unreadable += 1;
                    self.failed(key);
                    continue;
                };
                let labelled = !found.is_empty();
                if !self.record(&mut state, &key, &info.last_time, found) {
                    break 'sources;
                }
                if labelled {
                    outcome.labelled += 1;
                } else {
                    outcome.empty += 1;
                }
            }
        }
        // The only session there was: not told from an outage, so it is charged to none.
        if unavailable.is_some() {
            outcome.unanswered += 1;
        }
        outcome
    }

    /// Runs a pass every [`EVERY`], for ever; the first at once.
    pub async fn run(mut self) {
        loop {
            let outcome = self.pass(OffsetDateTime::now_utc()).await;
            if outcome != Outcome::default() {
                eprintln!(
                    "labels: {} labelled, {} without a task, {} unattended, {} unreadable, {} refused, {} unanswered",
                    outcome.labelled,
                    outcome.empty,
                    outcome.skipped,
                    outcome.unreadable,
                    outcome.refused,
                    outcome.unanswered
                );
            }
            tokio::time::sleep(EVERY).await;
        }
    }
}
