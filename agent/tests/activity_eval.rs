//! The labels of the sessions, judged on labelled cases.
//!
//! Each case in `eval/activities.json` is a short account of a session and the activities it
//! holds: one for each activity of the common list, sessions with two, and work that cannot be
//! told. The model gets the instruction the setup gives for the labels and the list, answers the
//! `tasks` of the session, and the answer is read as the app reads it. The precision and the
//! recall are printed for each activity and for all of them together.
//!
//! The test that calls a model is ignored: set `CONSTRUCT_EVAL_URL` (a chat completions address),
//! `CONSTRUCT_EVAL_MODEL` and `CONSTRUCT_EVAL_API_KEY`, and `CONSTRUCT_EVAL_API_KEY_HEADER` when
//! the key goes in a header of its own instead of `Authorization: Bearer`. The test is synchronous, so it posts the request with `ureq` and does not
//! use the agent's own async model client.
//!
//! The model is `gpt-4.1`: the instruction asks for more than `gpt-4.1-mini` follows. The floor is
//! a regression floor, set under the lowest of three runs of it by about the difference between
//! runs, and not a target; the runs were of the earlier list (see [`PRECISION_FLOOR`]). A case that is `unclear` has no
//! activity of the list, and the model must mark one of its tasks `unclear`. The name of a task
//! must be the model's own words: one that copies a stretch of the session fails the test.
#![cfg(unix)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use construct_agent::activity::{common, label, tasks};
use serde::Deserialize;
use serde_json::Value;

/// The floor of the precision over all the cases. Carried over from the list of 27 activities and
/// 6 types, where it was about two labels under the lowest of three runs (0.878 to 0.917); not
/// measured again for the list of 45.
const PRECISION_FLOOR: f64 = 0.84;
/// The floor of the recall, carried over as the precision's is: there two labels under the lowest
/// of three runs (0.935 to 0.957).
const RECALL_FLOOR: f64 = 0.90;
/// The share of the `unclear` cases the model must mark: three of five, since the runs of the
/// earlier list marked four or five.
const UNCLEAR_FLOOR: f64 = 0.6;
/// The longest stretch of a session a task name may copy, in characters.
const MAX_COPY: usize = 30;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    session: String,
    expect: Vec<String>,
    /// True when the work is none of the activities and cannot be told: the model must say so.
    #[serde(default)]
    unclear: bool,
}

fn cases() -> Vec<Case> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/eval/activities.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("the eval file"))
        .expect("the cases of the eval")
}

#[test]
fn the_cases_cover_every_activity_and_a_pair() {
    let cases = cases();
    let mut names = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut pairs = 0;
    for case in &cases {
        assert!(names.insert(case.name.clone()), "{}: twice", case.name);
        assert!(!case.session.is_empty());
        assert_eq!(case.expect.is_empty(), case.unclear, "{}", case.name);
        for activity in &case.expect {
            assert_eq!(
                &tasks::activity_of(activity),
                activity,
                "{}: {activity} is not an activity",
                case.name
            );
            seen.insert(activity.clone());
        }
        pairs += usize::from(case.expect.len() >= 2);
    }
    for activity in common::names() {
        assert!(seen.contains(activity), "no case for {activity}");
    }
    assert!(pairs >= 2);
    assert!(cases.iter().filter(|c| c.unclear).count() >= 2);
}

fn ask(agent: &ureq::Agent, system: &str, session: &str) -> Vec<tasks::Task> {
    let url = std::env::var("CONSTRUCT_EVAL_URL").expect("set CONSTRUCT_EVAL_URL");
    let model = std::env::var("CONSTRUCT_EVAL_MODEL").expect("set CONSTRUCT_EVAL_MODEL");
    let key = std::env::var("CONSTRUCT_EVAL_API_KEY").expect("set CONSTRUCT_EVAL_API_KEY");
    let body = label::request_body(
        &model,
        system,
        &label::user_text(&format!("tool: claude\nsession: eval\n\n{session}")),
    );
    let mut request = agent.post(&url).header("content-type", "application/json");
    request = match std::env::var("CONSTRUCT_EVAL_API_KEY_HEADER") {
        Ok(header) => request.header(header, key),
        Err(_) => request.header("authorization", format!("Bearer {key}")),
    };
    let text = request
        .send(body.to_string())
        .expect("the model answers")
        .body_mut()
        .read_to_string()
        .expect("a reply");
    let reply: Value = serde_json::from_str(&text).expect("a JSON reply");
    let text = label::reply_text(&reply).expect("a text answer");
    // Read as the agent reads the answer it labels with; a garbled answer is no task.
    label::read_answer(text, "claude", "eval").unwrap_or_default()
}

/// Whether `name` copies a stretch of `session` of more than [`MAX_COPY`] characters.
fn copies(name: &str, session: &str) -> bool {
    let chars: Vec<char> = name.chars().collect();
    chars
        .windows(MAX_COPY + 1)
        .any(|window| session.contains(&window.iter().collect::<String>()))
}

#[derive(Default)]
struct Count {
    right: usize,
    said: usize,
    wanted: usize,
}

fn ratio(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        1.0
    } else {
        #[allow(clippy::cast_precision_loss)]
        let ratio = part as f64 / whole as f64;
        ratio
    }
}

#[test]
#[ignore = "calls a model: set CONSTRUCT_EVAL_URL, CONSTRUCT_EVAL_MODEL and CONSTRUCT_EVAL_API_KEY"]
fn the_labels_meet_the_floor() {
    // The instruction the agent gives the model for the labels, with the list of activities.
    let system = label::system_text();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into();
    let mut per: BTreeMap<String, Count> = BTreeMap::new();
    let mut report = String::new();
    let (mut unclear_cases, mut unclear_marked, mut copied) = (0_usize, 0_usize, 0_usize);
    for case in cases() {
        let answer = ask(&agent, &system, &case.session);
        if case.unclear {
            unclear_cases += 1;
            let marked = answer.iter().any(|task| task.unclear);
            unclear_marked += usize::from(marked);
            if !marked {
                writeln!(report, "MISS {}: not marked unclear", case.name).unwrap();
            }
        } else {
            let got: BTreeSet<&String> = answer
                .iter()
                .map(|task| &task.activity)
                .filter(|activity| !activity.is_empty())
                .collect();
            let wanted: BTreeSet<&String> = case.expect.iter().collect();
            if wanted != got {
                writeln!(
                    report,
                    "MISS {}: expected {wanted:?}, got {got:?}",
                    case.name
                )
                .unwrap();
            }
            for activity in wanted.union(&got) {
                let count = per.entry((*activity).clone()).or_default();
                count.wanted += usize::from(wanted.contains(*activity));
                count.said += usize::from(got.contains(*activity));
                count.right += usize::from(wanted.contains(*activity) && got.contains(*activity));
            }
        }
        for task in &answer {
            if copies(&task.name, &case.session) || task.name.chars().count() > tasks::MAX_NAME {
                copied += 1;
                writeln!(report, "QUOTE {}: a name copies the session", case.name).unwrap();
            }
        }
    }
    writeln!(
        report,
        "{:<36} {:>9} {:>7}",
        "activity", "precision", "recall"
    )
    .unwrap();
    let mut total = Count::default();
    for (activity, count) in &per {
        writeln!(
            report,
            "{activity:<36} {:>9.2} {:>7.2}",
            ratio(count.right, count.said),
            ratio(count.right, count.wanted)
        )
        .unwrap();
        total.right += count.right;
        total.said += count.said;
        total.wanted += count.wanted;
    }
    let (precision, recall) = (
        ratio(total.right, total.said),
        ratio(total.right, total.wanted),
    );
    writeln!(
        report,
        "all: precision {precision:.3}, recall {recall:.3}, floors {PRECISION_FLOOR} and {RECALL_FLOOR}; unclear marked \
         {unclear_marked}/{unclear_cases}; names that copy the session {copied}"
    )
    .unwrap();
    println!("{report}");
    assert!(
        precision >= PRECISION_FLOOR && recall >= RECALL_FLOOR,
        "{report}"
    );
    assert!(
        ratio(unclear_marked, unclear_cases) >= UNCLEAR_FLOOR && copied == 0,
        "{report}"
    );
}
