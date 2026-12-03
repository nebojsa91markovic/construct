//! The tools a PM's chat has for work that no tool wrote down: `upload_work`, for a transcript, a
//! chat or an e-mail the PM gives with its day, and `urgent_request`, for a request that cut into
//! the work. The rules are in [`crate::activity::upload`] and [`crate::activity::urgent`]; these
//! tools only carry the words to them and say plainly what was counted and what is still a
//! question for the PM.
//!
//! The text of an upload goes to the record files of the agent and nowhere else. A result never
//! repeats it.

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use chrono::{FixedOffset, Local, NaiveDateTime, TimeZone};
use connectors::Record;
use serde::Deserialize;

use super::tool::ChatTool;
use crate::activity::rules::{SessionMinutes, blocks, minute_number};
use crate::activity::upload::{self, Kind, Upload};
use crate::activity::urgent::{self, Request, Urgent};
use crate::activity::{Feed, tasks};
use crate::records::{FileSink, Sink};

/// The name the model calls the upload tool by.
pub const UPLOAD: &str = "upload_work";
/// The name the model calls the tool of urgent requests by.
pub const URGENT: &str = "urgent_request";

const BAD_ARGUMENTS: &str = "the arguments are not valid for this tool";
const NOT_READY: &str = "the activity time is not ready yet: try again in a minute";

const UPLOAD_SCHEMA: &str = r#"{"type":"object","properties":{"kind":{"type":"string","enum":["transcript","chat","email"],"description":"What the text is."},"date":{"type":"string","description":"The day the text is from, as YYYY-MM-DD, in the person's time zone."},"text":{"type":"string","description":"The text, as the person gave it. Clock times at the start of a line (10:32 Anna: ...) give the time."},"start":{"type":"string","description":"HH:MM, 24 hours: when it started. Only for a text with no clock times, with minutes."},"minutes":{"type":"integer","description":"How long it lasted. Only for a text with no clock times, with start."}},"required":["kind","date","text"],"additionalProperties":false}"#;

const URGENT_SCHEMA: &str = r#"{"type":"object","properties":{"title":{"type":"string","description":"What the request is, in a few words."},"received":{"type":"string","description":"When it came in, as YYYY-MM-DD HH:MM in the person's time zone."},"ticket":{"type":"string","description":"The ticket the work for it is on, when the person says so."},"project":{"type":"string","description":"The project (a folder name) the work for it is in, when the person says so."}},"required":["title","received"],"additionalProperties":false}"#;

/// How the tools read the sessions of the store, as they are before an urgent request takes any
/// of their time.
pub type Sessions = Arc<dyn Fn() -> Result<Vec<SessionMinutes>, &'static str> + Send + Sync>;

/// The sessions of `feed`, read on `runtime`.
#[must_use]
pub fn sessions_of(feed: &Feed, runtime: &tokio::runtime::Handle) -> Sessions {
    let (feed, runtime) = (feed.clone(), runtime.clone());
    Arc::new(move || {
        let store = feed.readable_store().map_err(|_| NOT_READY)?;
        runtime
            .block_on(async { Ok(store.session_minutes().await?.to_vec()) })
            .map_err(|_: crate::database::Error| NOT_READY)
    })
}

/// The two tools, over the agent's data folder `dir`, with the clock times of the person read in
/// the time zone of this computer.
#[must_use]
pub fn tools(
    dir: &Path,
    feed: &Feed,
    urgent: &Urgent,
    sessions: Sessions,
) -> Vec<Arc<dyn ChatTool>> {
    make(dir, feed, urgent, sessions, None)
}

/// Like [`tools`], with the clock times read in `zone`: the clock of a test.
#[must_use]
pub fn tools_in(
    dir: &Path,
    feed: &Feed,
    urgent: &Urgent,
    sessions: Sessions,
    zone: FixedOffset,
) -> Vec<Arc<dyn ChatTool>> {
    make(dir, feed, urgent, sessions, Some(zone))
}

fn make(
    dir: &Path,
    feed: &Feed,
    urgent: &Urgent,
    sessions: Sessions,
    zone: Option<FixedOffset>,
) -> Vec<Arc<dyn ChatTool>> {
    let shared = Arc::new(Shared {
        dir: dir.to_owned(),
        feed: feed.clone(),
        urgent: urgent.clone(),
        sessions,
        zone,
    });
    vec![
        Arc::new(UploadWork(Arc::clone(&shared))),
        Arc::new(UrgentRequest(shared)),
    ]
}

struct Shared {
    dir: std::path::PathBuf,
    feed: Feed,
    urgent: Urgent,
    sessions: Sessions,
    /// The zone of the person's clock; this computer's when none.
    zone: Option<FixedOffset>,
}

impl Shared {
    /// The UTC time of a local `YYYY-MM-DD HH:MM`.
    fn utc(&self, text: &str) -> Option<String> {
        let text = text.trim();
        let naive = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").ok()?;
        let utc = match self.zone {
            Some(zone) => zone.from_local_datetime(&naive).earliest()?.to_utc(),
            None => Local.from_local_datetime(&naive).earliest()?.to_utc(),
        };
        Some(utc.format("%Y-%m-%dT%H:%M:%SZ").to_string())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UploadArguments {
    kind: String,
    date: String,
    text: String,
    start: Option<String>,
    minutes: Option<u32>,
}

struct UploadWork(Arc<Shared>);

/// The minutes the records count, by the rules of a session: the blocks of [`blocks`], each from
/// its first minute to its last, both counted.
fn counted(records: &[Record]) -> i64 {
    let minutes: Vec<i64> = records
        .iter()
        .filter_map(|r| minute_number(r.time()))
        .collect();
    blocks(&minutes)
        .iter()
        .map(|(first, last)| last - first + 1)
        .sum()
}

impl ChatTool for UploadWork {
    fn name(&self) -> &'static str {
        UPLOAD
    }

    fn description(&self) -> &'static str {
        "Adds a transcript, a chat or an e-mail thread the person gave you to their work time, \
         like a session of an AI tool. Use it when the person pastes or attaches such a text and \
         says what day it is from. The clock times at the start of its lines give the time. When \
         it has none, ask the person when it started and how long it lasted, and give start and \
         minutes. Give the text exactly as it came; the result never repeats it. The same text \
         again is not counted twice."
    }

    fn schema(&self) -> &'static str {
        UPLOAD_SCHEMA
    }

    fn line(&self, arguments: &str) -> String {
        serde_json::from_str::<UploadArguments>(arguments)
            .ok()
            .and_then(|a| Kind::parse(&a.kind))
            .map_or_else(
                || "Adding an upload to the time".to_owned(),
                |kind| format!("Adding a {} to the time", kind.name()),
            )
    }

    fn run(&self, arguments: &str) -> Result<String, String> {
        let a: UploadArguments =
            serde_json::from_str(arguments).map_err(|_| BAD_ARGUMENTS.to_owned())?;
        let kind = Kind::parse(&a.kind)
            .ok_or_else(|| "the kind must be transcript, chat or email".to_owned())?;
        let given = Upload {
            kind,
            date: &a.date,
            text: &a.text,
            start: a.start.as_deref(),
            minutes: a.minutes,
        };
        let id = upload::session_id(&given);
        let records = match self.0.zone {
            Some(zone) => upload::turns(&given, &id, &zone),
            None => upload::turns(&given, &id, &Local),
        }
        .map_err(|e| e.to_string())?;
        let mut sink = FileSink::new(&self.0.dir).with_recorder(self.0.feed.recorder());
        // The same text is the same upload when its first record is at the same time, in the order
        // written: a longer length from that start extends the count, a shorter adds nothing, and a
        // wrong start is corrected by deleting everything and uploading again.
        let before = sink
            .read_session(upload::SOURCE, &id)
            .map_err(|_| "the upload could not be checked".to_owned())?;
        let first = |all: &[Record]| all.first().map(|r| r.time().to_owned());
        if !before.is_empty() && first(&before) != first(&records) {
            return Err(format!(
                "This {} is already counted from another time ({} min), and that count stays. \
                 Only deleting everything lets the PM upload it again with a new start.",
                kind.name(),
                counted(&before)
            ));
        }
        for record in &records {
            sink.append(record)
                .map_err(|_| "the upload could not be saved".to_owned())?;
        }
        // The count is the active minutes of this upload alone, as stored. The Time tracker puts
        // every session on one timeline and shares a minute several have, so it may show less.
        let all = sink
            .read_session(upload::SOURCE, &id)
            .map_err(|_| "the upload could not be checked".to_owned())?;
        let minutes = counted(&all);
        if !before.is_empty() && minutes == counted(&before) {
            return Ok(format!(
                "This {} is already counted: {minutes} min. The count did not change.",
                kind.name()
            ));
        }
        Ok(format!(
            "Added a {} of {}: {minutes} min of {}. The text is kept on this computer only.",
            kind.name(),
            a.date.trim(),
            match kind.activity() {
                "" => crate::activity::tasks::NO_ACTIVITY,
                activity => activity,
            }
        ))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UrgentArguments {
    title: String,
    received: String,
    ticket: Option<String>,
    project: Option<String>,
}

struct UrgentRequest(Arc<Shared>);

impl ChatTool for UrgentRequest {
    fn name(&self) -> &'static str {
        URGENT
    }

    fn description(&self) -> &'static str {
        "Records an urgent request that cut into the person's work, and takes the work after it \
         that clearly belongs to it, so the Time tracker shows it apart. Work belongs to it only \
         when the ticket or the project it is on is the one given here. Never guess: when the \
         person did not say which ticket or project the request is about, call it without them, \
         then ask the person what the result asks, and call it again with the same title and \
         time and the answer. It never takes the time in Zulip or the mail."
    }

    fn schema(&self) -> &'static str {
        URGENT_SCHEMA
    }

    fn line(&self, _: &str) -> String {
        "Recording an urgent request".to_owned()
    }

    fn run(&self, arguments: &str) -> Result<String, String> {
        let a: UrgentArguments =
            serde_json::from_str(arguments).map_err(|_| BAD_ARGUMENTS.to_owned())?;
        let received = self
            .0
            .utc(&a.received)
            .ok_or_else(|| "the time must be written as YYYY-MM-DD HH:MM".to_owned())?;
        let title = tasks::short(&a.title);
        if title.is_empty() {
            return Err("the request needs a title".to_owned());
        }
        let request = Request {
            id: Request::id_of(&title, &received),
            title,
            received,
            ticket: a.ticket.unwrap_or_default().trim().to_owned(),
            project: a.project.unwrap_or_default().trim().to_owned(),
        };
        self.0
            .urgent
            .put(request.clone())
            .map_err(|_| "the request could not be saved".to_owned())?;
        let sessions = (self.0.sessions)().map_err(str::to_owned)?;
        let apart = urgent::split(sessions.clone(), std::slice::from_ref(&request));
        let taken = apart
            .iter()
            .filter(|s| s.tool == urgent::SOURCE)
            .flat_map(|s| s.minutes.iter())
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        let doubts = urgent::doubts(&request, &sessions);
        let mut answer = if taken > 0 {
            format!(
                "Saved. It takes {taken} active minutes of the work after it, shown apart as an urgent request."
            )
        } else {
            "Saved. No work after it belongs to it yet; later work on its ticket or project will."
                .to_owned()
        };
        if !doubts.is_empty() {
            let _ = write!(
                answer,
                " Not sure whether the work on {} belongs to it: ask the person, and call this \
                 again with the same title and time and its ticket or project if it does.",
                doubts.join(", ")
            );
        }
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutes_are_counted_by_blocks() {
        let at = |t: &str| {
            Record::Mark(connectors::Mark {
                tool: "upload".into(),
                session: "s".into(),
                time: format!("2026-11-12T{t}:00Z"),
                folder: String::new(),
                branch: String::new(),
                tools: Vec::new(),
            })
        };
        // 10:00..10:04 is one block of five minutes; 10:30 alone is a minute.
        let records = [at("10:00"), at("10:04"), at("10:30")];
        assert_eq!(counted(&records), 6);
    }
}
