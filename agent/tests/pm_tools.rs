//! What a PM tells the chat: an upload adds its time, an urgent request shows apart and takes the
//! later work that clearly belongs to it, an unclear case is a question, and `memory-erase`
//! removes the uploads and the requests.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use construct_agent::activity::rules::{SessionMinutes, minute_number};
use construct_agent::activity::urgent::{self, Urgent};
use construct_agent::activity::{Feed, upload};
use construct_agent::chat::pm::{self, Sessions, UPLOAD, URGENT};
use construct_agent::chat::tool::ChatTool;
use construct_agent::erase::OwnStore;
use serde_json::json;

fn session(project: &str, ticket: &str, minutes: &[&str]) -> SessionMinutes {
    SessionMinutes {
        tool: "claude".to_owned(),
        session: format!("{project}-{ticket}"),
        project: project.to_owned(),
        ticket: ticket.to_owned(),
        ticket_url: String::new(),
        area: String::new(),
        collection: String::new(),
        tasks: Vec::new(),
        unattended: false,
        minutes: minutes.iter().map(|m| minute_number(m).unwrap()).collect(),
    }
}

struct Rig {
    dir: std::path::PathBuf,
    urgent: Urgent,
    tools: Vec<Arc<dyn ChatTool>>,
}

impl Rig {
    fn new(name: &str, sessions: Vec<SessionMinutes>) -> Self {
        let dir = std::env::temp_dir().join(format!("pm-tools-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let urgent = Urgent::open(&dir);
        let read: Sessions = Arc::new(move || Ok(sessions.clone()));
        let utc = chrono::FixedOffset::east_opt(0).unwrap();
        let tools = pm::tools_in(&dir, &Feed::new(), &urgent, read, utc);
        Self { dir, urgent, tools }
    }

    fn call(&self, name: &str, arguments: &serde_json::Value) -> Result<String, String> {
        let tool = self.tools.iter().find(|t| t.name() == name).unwrap();
        tool.run(&arguments.to_string())
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const TRANSCRIPT: &str = "# Weekly sync\n10:00 Anna: the plan\n10:04 Bo: agreed\n10:09 Anna: done";

fn upload_files(rig: &Rig) -> usize {
    std::fs::read_dir(rig.dir.join("records").join(upload::SOURCE)).map_or(0, Iterator::count)
}

#[test]
fn a_fixture_upload_adds_its_time_once_and_keeps_the_text_in_the_agent() {
    let rig = Rig::new("upload", Vec::new());
    let args = json!({ "kind": "transcript", "date": "2026-11-12", "text": TRANSCRIPT });
    let said = rig.call(UPLOAD, &args).unwrap();
    assert!(said.contains("10 min of Meetings"), "{said}");
    assert!(!said.contains("Anna"), "the result never repeats the text");
    assert_eq!(upload_files(&rig), 1);
    let again = rig.call(UPLOAD, &args).unwrap();
    assert!(
        again.contains("already counted: 10 min. The count did not change."),
        "{again}"
    );
}

/// Stores only the first record of an upload, as a call that stopped after it would have.
fn store_first_record(rig: &Rig, kind: upload::Kind, text: &str) {
    use construct_agent::records::{FileSink, Sink};
    let given = upload::Upload {
        kind,
        date: "2026-11-12",
        text,
        start: None,
        minutes: None,
    };
    let id = upload::session_id(&given);
    let records = upload::turns(&given, &id, &chrono::Utc).unwrap();
    FileSink::new(&rig.dir).append(&records[0]).unwrap();
}

/// A chat with no clock times, from 09:00 for `minutes`.
fn timed(minutes: u32) -> serde_json::Value {
    json!({ "kind": "chat", "date": "2026-11-12", "text": "Notes", "start": "09:00",
        "minutes": minutes })
}

#[test]
fn a_retry_completes_a_half_stored_upload() {
    let rig = Rig::new("retry", Vec::new());
    store_first_record(&rig, upload::Kind::Transcript, TRANSCRIPT);
    let args = json!({ "kind": "transcript", "date": "2026-11-12", "text": TRANSCRIPT });
    let said = rig.call(UPLOAD, &args).unwrap();
    assert!(
        said.contains("Added a transcript of 2026-11-12: 10 min of Meetings"),
        "{said}"
    );
    let again = rig.call(UPLOAD, &args).unwrap();
    assert!(
        again.contains("already counted: 10 min. The count did not change."),
        "{again}"
    );
}

#[test]
fn a_retry_of_a_text_whose_times_are_not_in_order_is_completed_from_its_first_record() {
    let rig = Rig::new("unordered", Vec::new());
    let newest_first = "10:30 b\n10:00 a\n10:04 c";
    store_first_record(&rig, upload::Kind::Chat, newest_first);
    let args = json!({ "kind": "chat", "date": "2026-11-12", "text": newest_first });
    let said = rig.call(UPLOAD, &args).unwrap();
    assert!(said.contains("Added a chat of 2026-11-12: 6 min"), "{said}");
}

#[test]
fn a_longer_length_from_the_same_start_extends_the_count_and_another_start_is_refused() {
    let rig = Rig::new("length", Vec::new());
    let said = rig.call(UPLOAD, &timed(6)).unwrap();
    assert!(said.contains("Added a chat of 2026-11-12: 6 min"), "{said}");
    let said = rig.call(UPLOAD, &timed(30)).unwrap();
    assert!(
        said.contains("Added a chat of 2026-11-12: 30 min"),
        "{said}"
    );
    let said = rig.call(UPLOAD, &timed(10)).unwrap();
    assert!(
        said.contains("already counted: 30 min. The count did not change."),
        "{said}"
    );
    let mut moved = timed(10);
    moved["start"] = json!("10:00");
    let refused = rig.call(UPLOAD, &moved).unwrap_err();
    assert!(
        refused.contains("already counted from another time (30 min)"),
        "{refused}"
    );
}

#[test]
fn a_text_without_times_makes_the_model_ask() {
    let rig = Rig::new("ask", Vec::new());
    let plain = json!({ "kind": "email", "date": "2026-11-12", "text": "Hello, please look." });
    let asked = rig.call(UPLOAD, &plain).unwrap_err();
    assert!(asked.contains("Ask the PM"), "{asked}");
    assert_eq!(upload_files(&rig), 0);
    let given = json!({ "kind": "email", "date": "2026-11-12", "text": "Hello, please look.",
        "start": "14:00", "minutes": 20 });
    assert!(
        rig.call(UPLOAD, &given)
            .unwrap()
            .contains("20 min of Not classified")
    );
}

#[test]
fn an_urgent_request_shows_apart_and_an_unclear_one_asks() {
    let sessions = vec![
        session(
            "/w/shop",
            "SHOP-7",
            &["2026-11-12T10:05", "2026-11-12T10:06"],
        ),
        session("/w/blog", "", &["2026-11-12T10:07"]),
        // A second session over the same two minutes: they count once.
        session(
            "/w/shop-web",
            "SHOP-7",
            &["2026-11-12T10:05", "2026-11-12T10:06"],
        ),
    ];
    let rig = Rig::new("urgent", sessions.clone());
    let at = "2026-11-12 10:00";
    let said = rig
        .call(
            URGENT,
            &json!({ "title": "Fix the cart", "received": at, "ticket": "SHOP-7" }),
        )
        .unwrap();
    assert!(said.contains("takes 2 active minutes"), "{said}");
    assert!(!said.contains("Not sure"), "{said}");
    let split = urgent::split(sessions.clone(), &rig.urgent.list());
    let apart = split.iter().find(|s| s.tool == urgent::SOURCE).unwrap();
    assert_eq!(apart.tasks[0].activity, urgent::ACTIVITY);
    assert_eq!(apart.minutes.len(), 2);
    assert!(
        split
            .iter()
            .any(|s| s.project == "/w/blog" && s.minutes.len() == 1)
    );
    // The request names no ticket or project and there is later work: the PM is asked which.
    let unsure = rig
        .call(URGENT, &json!({ "title": "Shop is down", "received": at }))
        .unwrap();
    assert!(unsure.contains("No work after it belongs"), "{unsure}");
    assert!(
        unsure.contains("Not sure") && unsure.contains("SHOP-7"),
        "{unsure}"
    );
}

#[test]
fn memory_erase_removes_the_uploads_and_the_requests() {
    let rig = Rig::new(
        "erase",
        vec![session("/w/shop", "SHOP-7", &["2026-11-12T10:05"])],
    );
    rig.call(
        UPLOAD,
        &json!({ "kind": "chat", "date": "2026-11-12", "text": TRANSCRIPT }),
    )
    .unwrap();
    rig.call(
        URGENT,
        &json!({ "title": "Fix", "received": "2026-11-12 10:00", "ticket": "SHOP-7" }),
    )
    .unwrap();
    assert_eq!(upload_files(&rig), 1);
    assert!(rig.dir.join("urgent.json").exists());
    rig.urgent.erase().unwrap();
    assert_eq!(upload_files(&rig), 0);
    assert!(!rig.dir.join("records").join(upload::SOURCE).exists());
    assert!(!rig.dir.join("urgent.json").exists());
    assert!(rig.urgent.list().is_empty());
}
