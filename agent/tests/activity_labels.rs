//! The agent labels the sessions itself: one model call for each session of the person that has
//! no label. The Time tracker's numbers from these labels are tested with the store, in
//! `activity_findings.rs`.
#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use connectors::{Author, Record, Role, Turn};
use construct_agent::activity::label::{
    Answer, Ask, LABELS_FILE, LIST_VERSION, Labeller, MAX_FAILURES, MAX_SESSION, Outcome, PER_PASS,
    read_answer,
};
use construct_agent::records::{FileSink, Sink};
use construct_agent::settings::{Settings, Update};
use construct_agent::workspace::Workspace;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A model that answers by what the session says, keeps what it was asked, and can fail.
#[derive(Default)]
struct Fake {
    asked: Mutex<Vec<(String, String)>>,
    /// What it answers, to every call, instead of the usual.
    then: Mutex<Option<Answer>>,
    running: AtomicUsize,
    most_at_once: AtomicUsize,
}

impl Fake {
    fn answers(&self, reply: Answer) {
        *self.then.lock().unwrap() = Some(reply);
    }

    fn users(&self) -> Vec<String> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .map(|(_, user)| user.clone())
            .collect()
    }
}

#[async_trait]
impl Ask for Fake {
    async fn ask(&self, system: &str, user: &str) -> Answer {
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.most_at_once.fetch_max(now, Ordering::SeqCst);
        self.asked
            .lock()
            .unwrap()
            .push((system.to_owned(), user.to_owned()));
        tokio::task::yield_now().await;
        self.running.fetch_sub(1, Ordering::SeqCst);
        if let Some(other) = self.then.lock().unwrap().clone() {
            return other;
        }
        Answer::Text(if user.contains("competitors") {
            // The model names another tool and session: they are not trusted.
            r#"Here: [{"tool":"codex","session":"other","name":"Compare the rivals","product":"Atlas","activity":"Market analysis"}]"#
        } else if user.contains("weekly") {
            r#"[{"name":"Plan the weekly review","activity":"Roadmap planning"}]"#
        } else {
            "[]"
        }
        .to_owned())
    }
}

struct Rig {
    root: PathBuf,
    workspace: Arc<Workspace>,
    sink: FileSink,
    settings: Settings,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Rig {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "cb-labels-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let settings = Settings::open(&root.join("config")).unwrap();
        settings
            .apply(Update::parse(r#"{"collection":{"enabled":true}}"#).unwrap())
            .unwrap();
        Self {
            workspace: Arc::new(Workspace::open(&root.join("data")).unwrap()),
            sink: FileSink::new(&root.join("data")),
            settings,
            root,
        }
    }

    fn say(&mut self, session: &str, time: &str, author: Author, text: &str) {
        self.say_on(session, time, author, text, "");
    }

    fn say_on(&mut self, session: &str, time: &str, author: Author, text: &str, branch: &str) {
        self.sink
            .append(&Record::Turn(Turn {
                tool: "claude-code".into(),
                session: session.into(),
                time: time.into(),
                folder: "/w/atlas".into(),
                branch: branch.into(),
                role: Role::User,
                author,
                text: text.into(),
                tools: Vec::new(),
            }))
            .unwrap();
        self.sink.flush_session("claude-code", session).unwrap();
    }

    fn labeller(&self, model: Arc<Fake>) -> Labeller {
        Labeller::new(
            self.workspace.clone(),
            FileSink::new(&self.root.join("data")),
            self.settings.clone(),
            model,
        )
    }

    /// The tool and session of each task in `labels.json`.
    fn labelled(&self) -> Vec<(String, String, String)> {
        let text = self
            .workspace
            .read_whole(LABELS_FILE, 1 << 20)
            .unwrap_or_default();
        let root: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        root["tasks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| {
                (
                    t["tool"].as_str().unwrap().to_owned(),
                    t["session"].as_str().unwrap().to_owned(),
                    t["name"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }
}

fn now() -> OffsetDateTime {
    OffsetDateTime::parse("2026-11-12T12:00:00Z", &Rfc3339).unwrap()
}

#[tokio::test]
async fn each_session_is_asked_on_its_own_with_the_setups_instruction_and_the_label_is_the_sessions()
 {
    let mut rig = Rig::new();
    rig.say(
        "rivals",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "look at the competitors of Atlas",
    );
    rig.say(
        "plan",
        "2026-11-11T09:00:00Z",
        Author::Person,
        "prepare the weekly review",
    );
    let model = Arc::new(Fake::default());
    let outcome = rig.labeller(model.clone()).pass(now()).await;
    assert_eq!(
        outcome,
        Outcome {
            labelled: 2,
            ..Outcome::default()
        }
    );
    // One call for each session, one at a time, with the setup's instruction and the list.
    let asked = model.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2);
    assert_eq!(model.most_at_once.load(Ordering::SeqCst), 1);
    assert!(asked[0].0.contains("`tasks`") && asked[0].0.contains("Market analysis"));
    assert!(model.users().iter().any(|u| u.contains("competitors")));
    assert!(model.users().iter().any(|u| u.contains("weekly")));
    assert!(
        model
            .users()
            .iter()
            .all(|u| !(u.contains("competitors") && u.contains("weekly")))
    );
    // The tool and the session of a label are the session's, whatever the answer said.
    let mut got = rig.labelled();
    got.sort();
    assert_eq!(
        got,
        [
            (
                "claude-code".to_owned(),
                "plan".to_owned(),
                "Plan the weekly review".to_owned()
            ),
            (
                "claude-code".to_owned(),
                "rivals".to_owned(),
                "Compare the rivals".to_owned()
            ),
        ]
    );
}

#[tokio::test]
async fn a_session_labelled_already_is_not_asked_again() {
    let mut rig = Rig::new();
    rig.say(
        "setup",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the competitors",
    );
    rig.say(
        "mine",
        "2026-11-10T10:00:00Z",
        Author::Person,
        "the weekly review",
    );
    rig.say("blank", "2026-11-10T11:00:00Z", Author::Person, "hello");
    rig.workspace
        .write(
            "findings.json",
            r#"{"tasks":[{"tool":"claude-code","session":"setup","name":"Rivals","activity":"Market analysis"}]}"#,
        )
        .unwrap();
    let model = Arc::new(Fake::default());
    let first = rig.labeller(model.clone()).pass(now()).await;
    assert_eq!((first.labelled, first.empty), (1, 1));
    assert_eq!(model.users().len(), 2);
    assert!(model.users().iter().all(|u| !u.contains("competitors")));
    // Another pass, also in a new process: the labelled and the answered-for are not asked again.
    let again = rig.labeller(model.clone()).pass(now()).await;
    assert_eq!(again, Outcome::default());
    assert_eq!(model.users().len(), 2);
}

#[tokio::test]
async fn nothing_is_sent_when_findings_cannot_be_read() {
    let mut rig = Rig::new();
    rig.say(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the competitors",
    );
    // Half written: it is not known what the setup labelled.
    rig.workspace
        .write("findings.json", "{\"tasks\": [")
        .unwrap();
    let model = Arc::new(Fake::default());
    assert_eq!(
        rig.labeller(model.clone()).pass(now()).await,
        Outcome::default()
    );
    assert!(model.users().is_empty());
}

#[tokio::test]
async fn an_unattended_session_one_still_running_and_an_old_one_are_never_sent() {
    let mut rig = Rig::new();
    rig.say(
        "bot",
        "2026-11-10T09:00:00Z",
        Author::Unattended,
        "the competitors",
    );
    rig.say(
        "live",
        "2026-11-12T11:55:00Z",
        Author::Person,
        "the competitors",
    );
    rig.say(
        "old",
        "2026-10-01T09:00:00Z",
        Author::Person,
        "the competitors",
    );
    let model = Arc::new(Fake::default());
    let outcome = rig.labeller(model.clone()).pass(now()).await;
    assert_eq!(
        outcome,
        Outcome {
            skipped: 1,
            ..Outcome::default()
        }
    );
    assert!(model.users().is_empty());
}

#[tokio::test]
async fn a_source_that_is_off_is_not_read() {
    let mut rig = Rig::new();
    rig.say(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the competitors",
    );
    rig.settings
        .apply(Update::parse(r#"{"collection":{"claude_code":false}}"#).unwrap())
        .unwrap();
    let model = Arc::new(Fake::default());
    assert_eq!(
        rig.labeller(model.clone()).pass(now()).await,
        Outcome::default()
    );
    assert!(model.users().is_empty());
}

#[tokio::test]
async fn an_excerpt_is_the_persons_turns_spread_over_the_session_cut_to_the_size() {
    let mut rig = Rig::new();
    // Twenty-five turns of 700 characters each (a long session has more than thirty): more than
    // the excerpt may hold, and the last is about something the first are not.
    for minute in 0..25 {
        let topic = if minute == 24 {
            "the late topic"
        } else {
            "an early topic"
        };
        rig.say(
            "long",
            &format!("2026-11-10T09:{minute:02}:00Z"),
            Author::Person,
            &format!("{topic} {}", "x".repeat(700)),
        );
    }
    // An unattended turn is not in it.
    rig.say(
        "long",
        "2026-11-10T10:00:00Z",
        Author::Unattended,
        "a task notification",
    );
    // A key that stands across the cut of a turn (at 500 characters): it is hidden before the cut.
    rig.say(
        "key",
        "2026-11-10T09:00:00Z",
        Author::Person,
        &format!(
            "{} sk-abcdefghijklmnopqrstuvwxyz0123456789 {}",
            "y".repeat(490),
            "z".repeat(300)
        ),
    );
    let model = Arc::new(Fake::default());
    rig.labeller(model.clone()).pass(now()).await;
    let users = model.users();
    assert_eq!(users.len(), 2);
    let long = users.iter().find(|u| u.contains("session: long")).unwrap();
    let excerpt = long.split("\n\nAnswer with only").next().unwrap();
    // Ten turns, each cut to 500 characters, and the whole within the cap.
    let turns: Vec<&str> = excerpt.lines().filter(|l| l.contains("] user: ")).collect();
    assert_eq!(turns.len(), 10);
    for turn in &turns {
        let text = turn.split("] user: ").nth(1).unwrap();
        assert_eq!(text.chars().count(), 500, "{turn}");
    }
    assert!(
        excerpt.chars().count() <= MAX_SESSION,
        "{}",
        excerpt.chars().count()
    );
    // From the first to the last of the session.
    assert!(turns[0].contains("an early topic"));
    assert!(turns[9].contains("the late topic"));
    assert!(!excerpt.contains("task notification"));
    let key = users.iter().find(|u| u.contains("session: key")).unwrap();
    assert!(
        !key.contains("sk-abc") && !key.contains("abcdefghijkl"),
        "{key}"
    );
}

#[tokio::test]
async fn a_call_with_no_answer_ends_the_pass_and_does_not_count_against_the_session() {
    let mut rig = Rig::new();
    rig.say(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the competitors",
    );
    rig.say(
        "b",
        "2026-11-10T10:00:00Z",
        Author::Person,
        "the weekly review",
    );
    let model = Arc::new(Fake::default());
    model.answers(Answer::Unavailable);
    let mut labeller = rig.labeller(model.clone());
    // Far more passes than MAX_FAILURES: an outage parks no session. The second session is tried
    // too, to tell an outage from a session the model cannot take.
    for _ in 0..=MAX_FAILURES + 2 {
        let outcome = labeller.pass(now()).await;
        assert_eq!(
            outcome,
            Outcome {
                unanswered: 1,
                ..Outcome::default()
            }
        );
    }
    assert_eq!(
        model.users().len(),
        2 * (usize::try_from(MAX_FAILURES).unwrap() + 3)
    );
    // The model is back: both are labelled.
    *model.then.lock().unwrap() = None;
    let outcome = labeller.pass(now()).await;
    assert_eq!(outcome.labelled + outcome.empty, 2);
}

#[tokio::test]
async fn an_unreadable_answer_is_tried_again_and_the_third_leaves_the_session_alone() {
    let mut rig = Rig::new();
    rig.say(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the competitors",
    );
    let model = Arc::new(Fake::default());
    model.answers(Answer::Text("I cannot tell.".to_owned()));
    let mut labeller = rig.labeller(model.clone());
    for _ in 0..MAX_FAILURES {
        assert_eq!(
            labeller.pass(now()).await,
            Outcome {
                unreadable: 1,
                ..Outcome::default()
            }
        );
    }
    // Left alone until the agent starts again, even when the model would answer now.
    *model.then.lock().unwrap() = None;
    assert_eq!(labeller.pass(now()).await, Outcome::default());
    assert_eq!(model.users().len(), usize::try_from(MAX_FAILURES).unwrap());
    // A new process tries it again.
    assert_eq!(rig.labeller(model.clone()).pass(now()).await.labelled, 1);
}

#[tokio::test]
async fn one_pass_asks_about_no_more_sessions_than_the_cap_and_the_next_asks_the_rest() {
    let mut rig = Rig::new();
    for n in 0..PER_PASS + 3 {
        rig.say(
            &format!("s{n:03}"),
            "2026-11-10T09:00:00Z",
            Author::Person,
            "the weekly review",
        );
    }
    let model = Arc::new(Fake::default());
    let mut labeller = rig.labeller(model.clone());
    assert_eq!(labeller.pass(now()).await.labelled, PER_PASS);
    assert_eq!(model.users().len(), PER_PASS);
    assert_eq!(labeller.pass(now()).await.labelled, 3);
    assert_eq!(model.users().len(), PER_PASS + 3);
}

/// A model that refuses one session and labels the rest.
struct Picky;
#[async_trait]
impl Ask for Picky {
    async fn ask(&self, _: &str, user: &str) -> Answer {
        if user.contains("refuse me") {
            Answer::Refused
        } else {
            Answer::Text(
                r#"[{"name":"Plan the weekly review","activity":"Roadmap planning"}]"#.to_owned(),
            )
        }
    }
}

#[tokio::test]
async fn a_refused_session_is_charged_to_itself_and_does_not_hold_back_the_others() {
    let mut rig = Rig::new();
    // Newest first: "b" leads every pass, and the model refuses it.
    rig.say(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    rig.say("b", "2026-11-10T10:00:00Z", Author::Person, "refuse me");
    let mut labeller = Labeller::new(
        rig.workspace.clone(),
        FileSink::new(&rig.root.join("data")),
        rig.settings.clone(),
        Arc::new(Picky),
    );
    // The refusal is counted and the pass goes on to the session behind.
    let first = labeller.pass(now()).await;
    assert_eq!((first.refused, first.labelled), (1, 1));
    for _ in 1..MAX_FAILURES {
        assert_eq!(
            labeller.pass(now()).await,
            Outcome {
                refused: 1,
                ..Outcome::default()
            }
        );
    }
    // After the third refusal it is left alone.
    assert_eq!(labeller.pass(now()).await, Outcome::default());
}

#[tokio::test]
async fn labels_of_old_sessions_stay_and_a_file_over_its_limit_drops_the_oldest_not_the_answer() {
    let mut rig = Rig::new();
    rig.say(
        "a",
        "2026-11-08T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    let model = Arc::new(Fake::default());
    assert_eq!(rig.labeller(model.clone()).pass(now()).await.labelled, 1);
    // Three weeks on, the session is out of the window but its label is still there.
    rig.say(
        "b",
        "2026-11-30T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    let later = now() + time::Duration::days(19);
    assert_eq!(rig.labeller(model.clone()).pass(later).await.labelled, 1);
    assert_eq!(rig.labelled().len(), 2);
    // With a limit that holds one entry, the answer just paid for is kept even when its session
    // is older than every other in the file, and the pass is not stuck.
    rig.say(
        "e",
        "2026-11-26T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    let even_later = now() + time::Duration::days(20);
    let mut small = rig.labeller(model.clone()).with_file_limit(330);
    assert_eq!(small.pass(even_later).await.labelled, 1);
    let text = rig.workspace.read_whole(LABELS_FILE, 1 << 20).unwrap();
    assert!(text.len() <= 330, "{}", text.len());
    let got = rig.labelled();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].1, "e");
    // Nothing that was dropped is asked about again in this process.
    let asked = model.users().len();
    assert_eq!(small.pass(even_later).await, Outcome::default());
    assert_eq!(model.users().len(), asked);
}

/// A model that is unavailable for one session and labels the others.
struct Moody(&'static str);

#[async_trait]
impl Ask for Moody {
    async fn ask(&self, _: &str, user: &str) -> Answer {
        if user.contains(self.0) {
            Answer::Unavailable
        } else {
            Answer::Text(
                r#"[{"name":"Plan the weekly review","activity":"Roadmap planning"}]"#.to_owned(),
            )
        }
    }
}

#[tokio::test]
async fn a_session_the_model_fails_on_does_not_hold_back_the_ones_behind_it() {
    let mut rig = Rig::new();
    rig.say(
        "old",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    rig.say(
        "older",
        "2026-11-09T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    // The newest is first in every pass, and the model fails on it every time.
    rig.say(
        "bad",
        "2026-11-11T09:00:00Z",
        Author::Person,
        "a session that makes it fail",
    );
    let mut labeller = Labeller::new(
        rig.workspace.clone(),
        FileSink::new(&rig.root.join("data")),
        rig.settings.clone(),
        Arc::new(Moody("makes it fail")),
    );
    let outcome = labeller.pass(now()).await;
    assert_eq!(outcome.labelled, 2);
    assert_eq!(rig.labelled().len(), 2);
}

/// A model that refuses every session until it is fixed.
struct WrongModel(Arc<std::sync::atomic::AtomicBool>);
#[async_trait]
impl Ask for WrongModel {
    async fn ask(&self, _: &str, _: &str) -> Answer {
        if self.0.load(Ordering::SeqCst) {
            Answer::Text(
                r#"[{"name":"Plan the weekly review","activity":"Roadmap planning"}]"#.to_owned(),
            )
        } else {
            Answer::Refused
        }
    }
}

#[tokio::test]
async fn the_same_refusal_for_session_after_session_charges_none_and_ends_the_pass() {
    let mut rig = Rig::new();
    for n in 0..5 {
        rig.say(
            &format!("s{n}"),
            "2026-11-10T09:00:00Z",
            Author::Person,
            "the weekly review",
        );
    }
    let fixed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut labeller = Labeller::new(
        rig.workspace.clone(),
        FileSink::new(&rig.root.join("data")),
        rig.settings.clone(),
        Arc::new(WrongModel(fixed.clone())),
    );
    // Far more passes than MAX_FAILURES: three calls each, and no session is left alone.
    for _ in 0..=MAX_FAILURES + 2 {
        let outcome = labeller.pass(now()).await;
        assert_eq!(
            outcome,
            Outcome {
                refused: 3,
                unanswered: 1,
                ..Outcome::default()
            }
        );
    }
    // The setting is fixed: every session is labelled.
    fixed.store(true, Ordering::SeqCst);
    assert_eq!(labeller.pass(now()).await.labelled, 5);
}

#[tokio::test]
async fn a_secret_in_the_branch_is_hidden_and_a_long_header_does_not_pass_the_cap() {
    let mut rig = Rig::new();
    let branch = format!("fix/token=abcdef0123456789 {}", "b".repeat(7_000));
    for minute in 0..12 {
        rig.say_on(
            "wide",
            &format!("2026-11-10T09:{minute:02}:00Z"),
            Author::Person,
            &"w".repeat(700),
            &branch,
        );
    }
    let model = Arc::new(Fake::default());
    rig.labeller(model.clone()).pass(now()).await;
    let users = model.users();
    let excerpt = users[0].split("\n\nAnswer with only").next().unwrap();
    assert!(
        !excerpt.contains("abcdef0123456789"),
        "the branch is masked"
    );
    // The header and ten turns are over the cap: it is cut to exactly the cap.
    assert_eq!(excerpt.chars().count(), MAX_SESSION);
}

#[tokio::test]
async fn a_labels_file_that_cannot_be_written_labels_nothing_and_counts_nothing() {
    let mut rig = Rig::new();
    rig.say(
        "a",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    // A folder where the file goes: the save fails.
    rig.workspace.write("labels.json/x", "x").unwrap();
    let model = Arc::new(Fake::default());
    let outcome = rig.labeller(model.clone()).pass(now()).await;
    assert_eq!(outcome, Outcome::default());
    assert_eq!(model.users().len(), 1);
}

#[test]
fn an_answer_keeps_every_task_also_several_of_one_activity() {
    let task =
        |name: &str, activity: &str| format!(r#"{{"name":"{name}","activity":"{activity}"}}"#);
    let answer = format!(
        "[{}]",
        [
            task("Interview the first buyer", "Customer interviews"),
            task("Interview the second buyer", "Customer interviews"),
            task("Plan the quarter", "Roadmap planning")
        ]
        .join(",")
    );
    let got = read_answer(&answer, "claude-code", "s1").unwrap();
    let names: Vec<&str> = got.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Interview the first buyer",
            "Interview the second buyer",
            "Plan the quarter"
        ]
    );
}

/// A file of the labels from before the list had versions: one answer in the window, one older.
const EARLIER_LABELS: &str = r#"{"tasks":[{"tool":"claude-code","session":"old","name":"Old plan","activity":"Planning"},{"tool":"claude-code","session":"mine","name":"Old review","activity":"Planning"}],"sessions":[{"tool":"claude-code","session":"old","last":"2026-09-01T09:00:00Z"},{"tool":"claude-code","session":"mine","last":"2026-11-10T09:00:00Z"}]}"#;

#[tokio::test]
async fn answers_under_an_earlier_list_and_dead_setup_labels_are_asked_again_in_the_window() {
    let mut rig = Rig::new();
    rig.say(
        "old",
        "2026-09-01T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    rig.say(
        "mine",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    rig.say(
        "dead",
        "2026-11-10T10:00:00Z",
        Author::Person,
        "the competitors",
    );
    rig.say(
        "live",
        "2026-11-10T11:00:00Z",
        Author::Person,
        "the competitors",
    );
    let findings = r#"{"trackers":[{"name":"YouTrack"}],"tasks":[{"tool":"claude-code","session":"dead","name":"Rivals","activity":"Planning"},{"tool":"claude-code","session":"live","name":"Rivals","activity":"Market analysis"}]}"#;
    rig.workspace.write("findings.json", findings).unwrap();
    rig.workspace.write(LABELS_FILE, EARLIER_LABELS).unwrap();
    let model = Arc::new(Fake::default());
    let outcome = rig.labeller(model.clone()).pass(now()).await;
    assert_eq!((outcome.labelled, outcome.empty), (2, 0));
    // The earlier answer in the window and the setup's dead label are asked again; the older
    // answer and the setup's live label are not, and the setup's file is left as it is.
    let mut got: Vec<(String, String)> = rig
        .labelled()
        .into_iter()
        .map(|(_, session, name)| (session, name))
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            ("dead".to_owned(), "Compare the rivals".to_owned()),
            ("mine".to_owned(), "Plan the weekly review".to_owned()),
            ("old".to_owned(), "Old plan".to_owned()),
        ]
    );
    assert_eq!(
        rig.workspace.read_whole("findings.json", 1 << 20).unwrap(),
        findings
    );
    let labels: serde_json::Value =
        serde_json::from_str(&rig.workspace.read_whole(LABELS_FILE, 1 << 20).unwrap()).unwrap();
    let list_of = |session: &str| {
        labels["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["session"] == session)
            .unwrap()["list"]
            .clone()
    };
    assert_eq!(list_of("mine"), LIST_VERSION);
    assert_eq!(list_of("old"), 1);
    // Once is enough: the next pass, also in a new process, asks nothing.
    let asked = model.users().len();
    assert_eq!(
        rig.labeller(model.clone()).pass(now()).await,
        Outcome::default()
    );
    assert_eq!(model.users().len(), asked);
}

#[tokio::test]
async fn a_paused_collection_asks_nothing_and_the_sessions_are_asked_when_it_is_on_again() {
    let mut rig = Rig::new();
    rig.say(
        "mine",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    rig.say(
        "dead",
        "2026-11-10T10:00:00Z",
        Author::Person,
        "the competitors",
    );
    // No file of the labels yet, and the setup's label is dead.
    rig.workspace
        .write(
            "findings.json",
            r#"{"tasks":[{"tool":"claude-code","session":"dead","name":"Rivals","activity":"Communication"}]}"#,
        )
        .unwrap();
    rig.workspace.write(LABELS_FILE, EARLIER_LABELS).unwrap();
    rig.settings
        .apply(Update::parse(r#"{"collection":{"enabled":false}}"#).unwrap())
        .unwrap();
    let model = Arc::new(Fake::default());
    let mut labeller = rig.labeller(model.clone());
    assert_eq!(labeller.pass(now()).await, Outcome::default());
    assert!(model.users().is_empty());
    rig.settings
        .apply(Update::parse(r#"{"collection":{"enabled":true}}"#).unwrap())
        .unwrap();
    assert_eq!(labeller.pass(now()).await.labelled, 2);
}

#[tokio::test]
async fn an_answer_under_this_list_is_kept_even_with_no_activity_of_it() {
    let mut rig = Rig::new();
    rig.say(
        "mine",
        "2026-11-10T09:00:00Z",
        Author::Person,
        "the weekly review",
    );
    let model = Arc::new(Fake::default());
    model.answers(Answer::Text(
        r#"[{"name":"Plan the weekly review","activity":"Planning"}]"#.to_owned(),
    ));
    assert_eq!(rig.labeller(model.clone()).pass(now()).await.labelled, 1);
    assert_eq!(
        rig.labeller(model.clone()).pass(now()).await,
        Outcome::default()
    );
    assert_eq!(model.users().len(), 1);
}

#[tokio::test]
async fn a_dead_setup_label_with_no_labels_file_is_asked_and_a_live_one_is_not() {
    let mut rig = Rig::new();
    rig.say(
        "dead",
        "2026-11-10T10:00:00Z",
        Author::Person,
        "the competitors",
    );
    rig.say(
        "live",
        "2026-11-10T11:00:00Z",
        Author::Person,
        "the weekly review",
    );
    rig.workspace
        .write(
            "findings.json",
            r#"{"tasks":[{"tool":"claude-code","session":"dead","name":"Rivals","activity":"Documentation"},{"tool":"claude-code","session":"live","name":"Plan","activity":"Roadmap planning"}]}"#,
        )
        .unwrap();
    let model = Arc::new(Fake::default());
    assert_eq!(rig.labeller(model.clone()).pass(now()).await.labelled, 1);
    assert_eq!(model.users().len(), 1);
    assert!(model.users()[0].contains("competitors"));
}

#[test]
fn an_answer_is_read_as_the_setup_reads_its_labels() {
    let got = read_answer(
        r#"ok [{"name":"Size it","activity":"market analysis","tool":"x","session":"y"}] done"#,
        "claude-code",
        "s1",
    )
    .unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].activity, "Market analysis");
    assert!(read_answer("no list here", "claude-code", "s1").is_none());
    assert_eq!(read_answer("[]", "claude-code", "s1").unwrap().len(), 0);
}
