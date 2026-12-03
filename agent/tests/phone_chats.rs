//! The chats a paired phone sends, over the sync commands of the channel: a real chat over real
//! files, the engine the phone talks to, and a test phone that is a list of JSON requests.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions use it too

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use connectors::Record;
use construct_agent::chat::{Chat, Deadlines, Link};
use construct_agent::erase::OwnStore;
use construct_agent::phone::live::Live;
use construct_agent::phone::sync::{Data, Engine, Zone};
use construct_agent::settings::{Settings, Update};
use serde_json::{Value, json};

mod common;

use common::scripted::{Turn, provider};

const PHONE_CHAT: &str = "7b1f3c52-0d0e-4f3e-9a52-3e0c6f4a1b10";

const T1: &str = "2026-11-30T08:00:00Z";
const T2: &str = "2026-11-30T08:00:07Z";
const T3: &str = "2026-11-30T08:01:30Z";

struct Rig {
    base: PathBuf,
    chat: Chat,
    engine: Engine,
    live: Arc<Live>,
    _rt: tokio::runtime::Runtime,
}

/// A time that is not the computer's: the phone's turns are told apart by theirs.
const NOON: &str = "2026-12-03T12:00:00Z";

impl Rig {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let base = std::env::temp_dir().join(format!(
            "cb-phone-chats-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&base);
        let data = base.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let settings = Settings::open(&base.join("config")).unwrap();
        // The computer's own answers come from a model that says "ok".
        let (addr, _) = provider((0..16).map(|_| Turn::Text("ok")).collect());
        settings
            .apply(
                Update::parse(
                    &json!({ "model": { "base_url": format!("http://{addr}/v1"), "model": "m",
                        "api_key": "k" } })
                    .to_string(),
                )
                .unwrap(),
            )
            .unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let chat = Chat::new(settings, &data, rt.handle().clone(), Deadlines::default()).unwrap();
        let live = Arc::new(Live {
            chat: chat.clone(),
            link: Link::default(),
            dashboard: None,
            numbers: None,
        });
        let engine = Engine::new(
            Arc::clone(&live) as Arc<dyn Data>,
            Arc::new(Zone(chrono_tz::Europe::Berlin, "Europe/Berlin".into())),
        );
        Self {
            base,
            chat,
            engine,
            live,
            _rt: rt,
        }
    }

    /// The person types `message` in the computer's chat `conversation` (a new one for ""); the
    /// conversation's id.
    fn type_on_the_computer(&self, conversation: &str, message: &str) -> String {
        let lines = Mutex::new(Vec::<Value>::new());
        self.chat.send(
            &json!({ "conversation": conversation, "message": message }).to_string(),
            &mut |l| {
                lines.lock().unwrap().push(serde_json::from_str(l).unwrap());
                true
            },
        );
        let lines = lines.into_inner().unwrap();
        assert!(lines.iter().any(|l| l["event"] == "done"), "{lines:?}");
        lines.iter().find(|l| l["event"] == "start").unwrap()["conversation"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// The time of the last item the phone would have if it copied `id` now.
    fn last_time(&self, id: &str) -> String {
        self.items(id).last().unwrap()["time"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn ask(&self, request: &Value) -> Value {
        self.engine.answer(request)
    }

    /// What the phone sends for one conversation.
    fn push(&self, id: &str, seen: Option<&str>, turns: &[(&str, &str, &str)]) -> Value {
        let turns: Vec<Value> = turns
            .iter()
            .map(|(role, time, text)| json!({ "role": role, "time": time, "text": text }))
            .collect();
        let mut request = json!({ "cmd": "sync-push-chat", "id": id, "turns": turns });
        if let Some(seen) = seen {
            request["seen"] = json!(seen);
        }
        self.ask(&request)
    }

    /// The chats of `sync-chats`, by id.
    fn listed(&self) -> Vec<Value> {
        let page = self.ask(&json!({ "cmd": "sync-chats" }));
        assert_eq!(page["ok"], true, "{page}");
        page["items"].as_array().unwrap().clone()
    }

    /// The items of one chat of `sync-chat`.
    fn items(&self, id: &str) -> Vec<Value> {
        let page = self.ask(&json!({ "cmd": "sync-chat", "id": id }));
        assert_eq!(page["ok"], true, "{page}");
        page["items"].as_array().unwrap().clone()
    }

    /// The records of a conversation as the desktop's `chat-get` gives them.
    fn get(&self, id: &str) -> Vec<Value> {
        self.chat
            .get(id)
            .iter()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// The ids of `chat-list`, the newest first.
    fn list(&self) -> Vec<String> {
        let list: Value = serde_json::from_str(&self.chat.list()).unwrap();
        list["conversations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["conversation"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The stored records of a conversation.
    fn stored(&self, id: &str) -> Vec<Record> {
        self.live
            .chat
            .conversations()
            .unwrap()
            .into_iter()
            .find(|(c, _)| c == id)
            .map(|(_, records)| records)
            .unwrap_or_default()
    }
}

impl Rig {
    /// How many files under the agent's data directory hold `needle`: a name of a file, or a text
    /// in one.
    fn files_with(&self, needle: &str) -> usize {
        fn walk(dir: &std::path::Path, needle: &str, found: &mut usize) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, needle, found);
                } else {
                    let named = path.to_string_lossy().contains(needle);
                    let holds = std::fs::read_to_string(&path).is_ok_and(|t| t.contains(needle));
                    if named || holds {
                        *found += 1;
                    }
                }
            }
        }
        let mut found = 0;
        walk(&self.base.join("data"), needle, &mut found);
        found
    }

    /// The `sync-chats` item of `id`.
    fn listed_chat(&self, id: &str) -> Value {
        self.listed()
            .into_iter()
            .find(|c| c["id"] == id)
            .unwrap_or_else(|| panic!("{id} is not in sync-chats"))
    }

    /// What the phone sends when it deleted `id` at `time`.
    fn delete_from_the_phone(&self, id: &str, time: &str) -> Value {
        self.ask(&json!({ "cmd": "sync-delete-chat", "id": id, "time": time }))
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// The turns of a conversation as `chat-get` shows them: role, time and text, nothing hidden.
fn shown(records: &[Value]) -> Vec<(String, String, String)> {
    records
        .iter()
        .filter(|r| r["kind"] == "turn")
        .map(|r| {
            (
                r["role"].as_str().unwrap().to_owned(),
                r["time"].as_str().unwrap().to_owned(),
                r["text"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn triple(role: &str, time: &str, text: &str) -> (String, String, String) {
    (role.into(), time.into(), text.into())
}

const FIRST: [(&str, &str, &str); 3] = [
    ("user", T1, "Where did I put the blue folder?"),
    ("assistant", T2, "On the shelf above the desk."),
    ("user", T3, "Thanks, found it."),
];

#[test]
fn a_chat_the_phone_started_is_in_the_list_and_in_the_chat_with_the_phones_id_and_times() {
    let rig = Rig::new();
    let answer = rig.push(PHONE_CHAT, None, &FIRST);
    assert_eq!(
        answer,
        json!({ "ok": true, "format": 3, "id": PHONE_CHAT, "forked": false, "added": 3 })
    );
    // `chat-list` and `chat-get` of the desktop.
    assert_eq!(rig.list(), [PHONE_CHAT]);
    let list: Value = serde_json::from_str(&rig.chat.list()).unwrap();
    assert_eq!(
        list["conversations"][0]["title"],
        "Where did I put the blue folder?"
    );
    assert_eq!(list["conversations"][0]["time"], T3);
    assert_eq!(
        shown(&rig.get(PHONE_CHAT)),
        [
            triple("user", T1, "Where did I put the blue folder?"),
            triple("assistant", T2, "On the shelf above the desk."),
            triple("user", T3, "Thanks, found it."),
        ]
    );
    // What says where it started is a hidden call: the window does not show it, and a person's
    // text is not changed.
    let hidden: Vec<_> = rig
        .get(PHONE_CHAT)
        .into_iter()
        .filter(|r| r["kind"] != "turn")
        .collect();
    assert!(hidden.iter().all(|r| r["hidden"] == true), "{hidden:?}");
    // `sync-chats` says where it was started; the items of the chat are the turns, with the
    // phone's times.
    let chats = rig.listed();
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0]["id"], PHONE_CHAT);
    assert_eq!(chats[0]["origin"], "phone");
    assert_eq!(chats[0]["started"], T1);
    assert_eq!(chats[0]["count"], 3);
    let items = rig.items(PHONE_CHAT);
    assert_eq!(items.len(), 3);
    assert_eq!(
        items[1],
        json!({ "kind": "message", "role": "assistant", "time": T2,
            "text": "On the shelf above the desk." })
    );
}

#[test]
fn the_same_turns_sent_twice_add_nothing() {
    let rig = Rig::new();
    rig.push(PHONE_CHAT, None, &FIRST);
    let before = rig.stored(PHONE_CHAT);
    let again = rig.push(PHONE_CHAT, None, &FIRST);
    assert_eq!(
        again,
        json!({ "ok": true, "format": 3, "id": PHONE_CHAT, "forked": false, "added": 0 })
    );
    assert_eq!(rig.stored(PHONE_CHAT), before);
    assert_eq!(rig.list(), [PHONE_CHAT]);
    // Sent in two parts, the second from the last turn of the first, and then sent again.
    let rig = Rig::new();
    let (head, tail) = FIRST.split_at(2);
    assert_eq!(rig.push(PHONE_CHAT, None, head)["added"], 2);
    assert_eq!(rig.push(PHONE_CHAT, Some(T2), tail)["added"], 1);
    assert_eq!(rig.push(PHONE_CHAT, None, &FIRST)["added"], 0);
    assert_eq!(rig.push(PHONE_CHAT, Some(T2), tail)["added"], 0);
    assert_eq!(shown(&rig.get(PHONE_CHAT)).len(), 3);
    // A resend whose turns are only some of the stored ones adds nothing either.
    assert_eq!(rig.push(PHONE_CHAT, None, &FIRST[..2])["added"], 0);
}

#[test]
fn a_phone_that_has_seen_the_computers_turns_goes_on_in_the_same_chat() {
    let rig = Rig::new();
    rig.push(PHONE_CHAT, None, &FIRST[..2]);
    let id = rig.type_on_the_computer(PHONE_CHAT, "Which shelf was that?");
    assert_eq!(id, PHONE_CHAT);
    // The phone copies the chat, and writes after the computer's answer.
    let seen = rig.last_time(PHONE_CHAT);
    let answer = rig.push(
        PHONE_CHAT,
        Some(&seen),
        &[("user", NOON, "The second one.")],
    );
    assert_eq!(answer["forked"], false);
    assert_eq!(answer["id"], PHONE_CHAT);
    assert_eq!(answer["added"], 1);
    let texts: Vec<String> = shown(&rig.get(PHONE_CHAT))
        .into_iter()
        .map(|t| t.2)
        .collect();
    assert_eq!(
        texts,
        [
            "Where did I put the blue folder?",
            "On the shelf above the desk.",
            "Which shelf was that?",
            "ok",
            "The second one.",
        ]
    );
    assert_eq!(rig.list(), [PHONE_CHAT]);
}

#[test]
fn both_sides_adding_turns_makes_a_fork_and_the_computers_chat_is_unchanged() {
    let rig = Rig::new();
    let id = rig.type_on_the_computer("", "What is the plan for Monday?");
    // The phone copies the chat as it is.
    let seen = rig.last_time(&id);
    let copied = rig.items(&id);
    assert_eq!(copied.len(), 2);
    // The computer goes on in the chat; the phone has not seen that.
    rig.type_on_the_computer(&id, "Move the demo to Tuesday.");
    let before = rig.stored(&id);
    let before_shown = rig.get(&id);

    // The phone, meanwhile, wrote two turns of its own after what it had copied.
    let phone_turns = [
        (
            "user",
            "2026-12-03T12:15:00Z",
            "Is the review in room four?",
        ),
        ("assistant", "2026-12-03T12:15:06Z", "Room four, yes."),
    ];
    let answer = rig.push(&id, Some(&seen), &phone_turns);
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["forked"], true);
    assert_eq!(answer["added"], 2);
    let fork = answer["id"].as_str().unwrap().to_owned();
    assert_ne!(fork, id);
    // The computer's chat is as it was, record for record and as the window shows it.
    assert_eq!(rig.stored(&id), before);
    assert_eq!(rig.get(&id), before_shown);
    // The fork: the earlier part (what the phone had copied), then the phone's turns with their
    // times; none of what the computer added.
    let forked = shown(&rig.get(&fork));
    let earlier: Vec<_> = shown(&rig.get(&id)).into_iter().take(2).collect();
    assert_eq!(forked[..2], earlier[..]);
    assert_eq!(
        forked[2..],
        [
            triple(
                "user",
                "2026-12-03T12:15:00Z",
                "Is the review in room four?"
            ),
            triple("assistant", "2026-12-03T12:15:06Z", "Room four, yes."),
        ]
    );
    assert_eq!(rig.list().len(), 2);
    // `sync-chats` says which one was continued on the phone.
    let chats = rig.listed();
    let origin_of = |chat: &str| {
        chats
            .iter()
            .find(|c| c["id"] == chat)
            .map(|c| c["origin"].clone())
            .unwrap()
    };
    assert_eq!(origin_of(&id), "computer");
    assert_eq!(origin_of(&fork), "continued");

    // Sent again, the same push gives the same fork and adds nothing.
    let again = rig.push(&id, Some(&seen), &phone_turns);
    assert_eq!(again["forked"], true);
    assert_eq!(again["id"], fork.as_str());
    assert_eq!(again["added"], 0);
    assert_eq!(rig.list().len(), 2);
    assert_eq!(rig.stored(&id), before);
    // The phone goes on in the fork, whose id it now has: no second fork.
    let more = rig.push(
        &fork,
        Some("2026-12-03T12:15:06Z"),
        &[("user", "2026-12-03T12:16:00Z", "Thanks.")],
    );
    assert_eq!(more["forked"], false);
    assert_eq!(more["id"], fork.as_str());
    assert_eq!(shown(&rig.get(&fork)).len(), 5);
}

#[test]
fn a_fork_holds_nothing_hidden_but_where_it_started() {
    let rig = Rig::new();
    let id = rig.type_on_the_computer("", "What is the plan for Monday?");
    let seen = rig.last_time(&id);
    rig.type_on_the_computer(&id, "Anything else?");
    let answer = rig.push(&id, Some(&seen), &[("user", NOON, "And the day after?")]);
    assert_eq!(answer["forked"], true);
    let fork = answer["id"].as_str().unwrap();
    // The facts of the moment and the markers of a harness's session are not carried over: they
    // are the computer's, and the fork has not been through them.
    let others: Vec<_> = rig
        .get(fork)
        .into_iter()
        .filter(|r| r["kind"] == "toolcall")
        .collect();
    assert_eq!(others.len(), 1, "{others:?}");
    assert_eq!(others[0]["name"], "chat_origin");
    assert_eq!(others[0]["hidden"], true);
}

#[test]
fn a_push_that_is_not_what_the_channel_takes_is_refused_and_stores_nothing() {
    let rig = Rig::new();
    let good = json!({ "role": "user", "time": T1, "text": "hello" });
    let cases = [
        // No turns, a turn with no text, a role that is none, a time that is not UTC.
        json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT, "turns": [] }),
        json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT,
            "turns": [{ "role": "user", "time": T1, "text": "" }] }),
        json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT,
            "turns": [{ "role": "tool", "time": T1, "text": "x" }] }),
        json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT,
            "turns": [{ "role": "user", "time": "2026-11-30T09:00:00+01:00", "text": "x" }] }),
        // Something the format does not have.
        json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT, "turns": [good], "after": 1 }),
        json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT,
            "turns": [{ "role": "user", "time": T1, "text": "x", "author": "me" }] }),
        json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT, "turns": [good], "seen": "later" }),
        json!({ "cmd": "sync-push-chat", "turns": [good] }),
    ];
    for case in cases {
        let answer = rig.ask(&case);
        assert_eq!(answer, json!({ "error": "invalid sync request" }), "{case}");
    }
    // An id that is not a conversation id, in any other form than the lower case one, is the
    // chat's to refuse.
    for id in [
        "not-an-id".to_owned(),
        PHONE_CHAT.to_uppercase(),
        String::new(),
    ] {
        let answer = rig.ask(&json!({ "cmd": "sync-push-chat", "id": id, "turns": [good] }));
        assert_eq!(answer, json!({ "error": "invalid chat" }), "{id}");
    }
    let too_many: Vec<Value> = (0..201).map(|_| good.clone()).collect();
    let answer = rig.ask(&json!({ "cmd": "sync-push-chat", "id": PHONE_CHAT, "turns": too_many }));
    assert_eq!(answer, json!({ "error": "invalid sync request" }));
    assert!(rig.list().is_empty());
    assert!(rig.listed().is_empty());
}

#[test]
fn two_turns_of_the_same_text_at_different_times_are_two_turns_and_a_resend_of_both_adds_none() {
    let rig = Rig::new();
    // Two turns of the same text a moment apart are two turns; the same one twice is one.
    let twice = [
        ("user", T1, "ok"),
        ("assistant", T2, "Noted."),
        ("user", T3, "ok"),
    ];
    assert_eq!(rig.push(PHONE_CHAT, None, &twice)["added"], 3);
    assert_eq!(rig.push(PHONE_CHAT, None, &twice)["added"], 0);
    assert_eq!(shown(&rig.get(PHONE_CHAT)).len(), 3);
}

const OTHER_CHAT: &str = "0b9c1f0e-1111-4222-8333-444455556666";

#[test]
fn a_chat_deleted_on_the_computer_is_gone_from_the_list_and_given_to_the_phone_as_deleted() {
    let rig = Rig::new();
    let id = rig.type_on_the_computer("", "What is the plan for Monday?");
    let kept = rig.type_on_the_computer("", "Where is the review?");
    assert_eq!(rig.chat.delete(&id), r#"{"deleted":1}"#);

    // `chat-list` and `chat-get` of the desktop no longer have it.
    assert_eq!(rig.list(), [kept.as_str()]);
    assert_eq!(rig.get(&id), [json!({ "error": "unknown conversation" })]);
    // `sync-chats` still has it, marked deleted, with no title and no items.
    let gone = rig.listed_chat(&id);
    assert_eq!(gone["deleted"], true);
    assert_eq!(gone["title"], "");
    assert_eq!(gone["count"], 0);
    let deleted_at = gone["deleted_at"].as_str().unwrap();
    assert!(deleted_at.ends_with('Z'), "{deleted_at}");
    assert!(rig.items(&id).is_empty());
    // A chat that is not deleted says nothing of it, as before.
    let live = rig.listed_chat(&kept);
    assert!(live.get("deleted").is_none() && live.get("deleted_at").is_none());
    assert_eq!(live["count"], 2);
    // The records stay, and the delete is no item of any chat.
    let stored = rig.stored(&id);
    assert!(
        stored
            .iter()
            .any(|r| matches!(r, Record::Turn(t) if t.text == "What is the plan for Monday?"))
    );
    assert_eq!(
        chat_core::handoff::deleted_at(&stored).as_deref(),
        Some(deleted_at)
    );
    assert!(rig.items(&kept).iter().all(|i| i["kind"] != "tool"));
}

#[test]
fn a_chat_deleted_on_the_phone_does_the_same_and_the_first_time_stays() {
    let rig = Rig::new();
    rig.push(PHONE_CHAT, None, &FIRST);
    let computers = rig.type_on_the_computer("", "Where is the review?");
    assert_eq!(rig.list().len(), 2);

    let answer = rig.delete_from_the_phone(PHONE_CHAT, NOON);
    assert_eq!(
        answer,
        json!({ "ok": true, "format": 3, "id": PHONE_CHAT, "deleted": true })
    );
    assert_eq!(rig.list(), [computers.as_str()]);
    assert_eq!(
        rig.get(PHONE_CHAT),
        [json!({ "error": "unknown conversation" })]
    );
    let gone = rig.listed_chat(PHONE_CHAT);
    assert_eq!(gone["deleted"], true);
    assert_eq!(gone["deleted_at"], NOON);
    assert_eq!(gone["count"], 0);
    assert_eq!(gone["origin"], "phone");
    // The turns the phone had pushed are kept.
    assert_eq!(
        rig.stored(PHONE_CHAT)
            .iter()
            .filter(|r| matches!(r, Record::Turn(_)))
            .count(),
        3
    );
    // The delete of a chat of the computer works the same way.
    assert_eq!(
        rig.delete_from_the_phone(&computers, "2026-12-03T12:30:00Z")["ok"],
        true
    );
    assert!(rig.list().is_empty());
    // Sent again with another time, it changes nothing: the first time stays.
    let before = rig.stored(PHONE_CHAT);
    assert_eq!(
        rig.delete_from_the_phone(PHONE_CHAT, "2026-12-09T09:00:00Z")["ok"],
        true
    );
    assert_eq!(rig.listed_chat(PHONE_CHAT)["deleted_at"], NOON);
    assert_eq!(rig.stored(PHONE_CHAT), before);
}

#[test]
fn a_delete_changes_the_token_of_the_chats_so_the_phone_copies_them_again() {
    let rig = Rig::new();
    rig.push(PHONE_CHAT, None, &FIRST);
    let check = |rig: &Rig| rig.ask(&json!({ "cmd": "sync-check" }))["tokens"]["chats"].clone();
    let before = check(&rig);
    let page = rig.ask(&json!({ "cmd": "sync-chats" }));
    rig.delete_from_the_phone(PHONE_CHAT, NOON);
    assert_ne!(check(&rig), before);
    // A page that was asked for with the old token is told that the part changed.
    let again = rig.ask(&json!({ "cmd": "sync-chats", "token": page["token"] }));
    assert_eq!(again["changed"], true, "{again}");
}

#[test]
fn turns_sent_again_for_a_deleted_chat_do_not_bring_it_back() {
    for deleted_on_the_phone in [false, true] {
        let rig = Rig::new();
        rig.push(PHONE_CHAT, None, &FIRST);
        if deleted_on_the_phone {
            rig.delete_from_the_phone(PHONE_CHAT, NOON);
        } else {
            assert_eq!(rig.chat.delete(PHONE_CHAT), r#"{"deleted":1}"#);
        }
        let before = rig.stored(PHONE_CHAT);
        let marked = rig.listed_chat(PHONE_CHAT);

        // The same push, a push that goes on after what the phone had, and one that starts from
        // nothing: none stores a turn, and each says the chat was deleted.
        let more = [("user", "2026-12-03T13:00:00Z", "One more thing.")];
        for (seen, turns) in [(None, &FIRST[..]), (Some(T3), &more[..]), (None, &more[..])] {
            let answer = rig.push(PHONE_CHAT, seen, turns);
            assert_eq!(
                answer,
                json!({ "ok": true, "format": 3, "id": PHONE_CHAT, "forked": false,
                    "added": 0, "deleted": true }),
                "{deleted_on_the_phone}"
            );
        }
        assert_eq!(rig.stored(PHONE_CHAT), before);
        assert!(rig.list().is_empty());
        assert_eq!(rig.listed().len(), 1);
        assert_eq!(rig.listed_chat(PHONE_CHAT), marked);
        assert!(rig.items(PHONE_CHAT).is_empty());
    }
}

#[test]
fn a_push_whose_chat_or_fork_was_deleted_makes_no_fork() {
    let rig = Rig::new();
    let id = rig.type_on_the_computer("", "What is the plan for Monday?");
    let seen = rig.last_time(&id);
    rig.type_on_the_computer(&id, "Move the demo to Tuesday.");
    let phone_turns = [(
        "user",
        "2026-12-03T12:15:00Z",
        "Is the review in room four?",
    )];
    let fork = rig.push(&id, Some(&seen), &phone_turns)["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(fork, id);

    // The fork is deleted on the computer, and the same push is sent again: it is not made again.
    assert_eq!(rig.chat.delete(&fork), r#"{"deleted":1}"#);
    let again = rig.push(&id, Some(&seen), &phone_turns);
    assert_eq!(again["forked"], true);
    assert_eq!(again["id"], fork.as_str());
    assert_eq!(again["added"], 0);
    assert_eq!(again["deleted"], true);
    assert_eq!(rig.list(), [id.as_str()]);

    // The chat itself is deleted: the push for it makes no fork, and no new chat comes of it.
    assert_eq!(rig.chat.delete(&id), r#"{"deleted":1}"#);
    let after = rig.push(&id, Some(&seen), &phone_turns);
    assert_eq!(after["id"], id.as_str());
    assert_eq!(after["forked"], false);
    assert_eq!(after["added"], 0);
    assert_eq!(after["deleted"], true);
    assert!(rig.list().is_empty());
    assert_eq!(rig.listed().len(), 2);
    assert!(rig.listed().iter().all(|c| c["deleted"] == true));
}

#[test]
fn a_chat_the_computer_does_not_have_is_marked_so_what_the_phone_sends_of_it_is_refused() {
    let rig = Rig::new();
    assert_eq!(rig.delete_from_the_phone(OTHER_CHAT, NOON)["ok"], true);
    assert!(rig.list().is_empty());
    let chat = rig.listed_chat(OTHER_CHAT);
    assert_eq!(chat["deleted"], true);
    assert_eq!(chat["deleted_at"], NOON);
    // Nothing of it is stored but the mark.
    let answer = rig.push(OTHER_CHAT, None, &FIRST);
    assert_eq!(answer["added"], 0);
    assert_eq!(answer["deleted"], true);
    assert!(
        rig.stored(OTHER_CHAT)
            .iter()
            .all(|r| !matches!(r, Record::Turn(_)))
    );
    assert!(rig.list().is_empty());
}

#[test]
fn a_delete_that_is_not_what_the_channel_takes_is_refused_and_marks_nothing() {
    let rig = Rig::new();
    let cases = [
        json!({ "cmd": "sync-delete-chat" }),
        json!({ "cmd": "sync-delete-chat", "id": PHONE_CHAT }),
        json!({ "cmd": "sync-delete-chat", "time": NOON }),
        json!({ "cmd": "sync-delete-chat", "id": 7, "time": NOON }),
        json!({ "cmd": "sync-delete-chat", "id": PHONE_CHAT, "time": "yesterday" }),
        json!({ "cmd": "sync-delete-chat", "id": PHONE_CHAT, "time": "2026-12-03T13:00:00+01:00" }),
        json!({ "cmd": "sync-delete-chat", "id": PHONE_CHAT, "time": NOON, "after": 1 }),
        json!({ "cmd": "sync-delete-chat", "id": PHONE_CHAT, "time": NOON, "reason": "x" }),
    ];
    for case in cases {
        assert_eq!(
            rig.ask(&case),
            json!({ "error": "invalid sync request" }),
            "{case}"
        );
    }
    // An id that is not a conversation id, in any other form than the lower case one.
    for id in [
        "not-an-id".to_owned(),
        PHONE_CHAT.to_uppercase(),
        String::new(),
    ] {
        assert_eq!(
            rig.delete_from_the_phone(&id, NOON),
            json!({ "error": "invalid chat" }),
            "{id}"
        );
    }
    assert!(rig.listed().is_empty());
    // While everything is being erased, no command is answered.
    let erasing = Engine::new(
        Arc::clone(&rig.live) as Arc<dyn Data>,
        Arc::new(Zone(chrono_tz::Europe::Berlin, "Europe/Berlin".into())),
    )
    .with_erasing(Arc::new(|| true));
    let answer =
        erasing.answer(&json!({ "cmd": "sync-delete-chat", "id": PHONE_CHAT, "time": NOON }));
    assert_eq!(answer, json!({ "error": "erasing" }));
    assert!(rig.listed().is_empty());
}

#[test]
fn delete_everything_leaves_no_chat_no_flag_and_no_record() {
    let rig = Rig::new();
    rig.push(PHONE_CHAT, None, &FIRST);
    let computers = rig.type_on_the_computer("", "Where is the review?");
    let alive = rig.type_on_the_computer("", "Keep this one");
    rig.delete_from_the_phone(PHONE_CHAT, NOON);
    assert_eq!(rig.chat.delete(&computers), r#"{"deleted":1}"#);
    rig.delete_from_the_phone(OTHER_CHAT, NOON);
    assert_eq!(rig.listed().len(), 4);
    assert!(rig.files_with("chat_deleted") > 0);
    assert!(rig.files_with(PHONE_CHAT) > 0);

    rig.chat.erase().unwrap();

    // No chat, no flag, no record: not in the lists, not in the store, not on the disk.
    assert!(rig.list().is_empty());
    assert!(rig.listed().is_empty());
    assert!(rig.chat.conversations().unwrap().is_empty());
    for id in [PHONE_CHAT, OTHER_CHAT, computers.as_str(), alive.as_str()] {
        assert!(rig.stored(id).is_empty(), "{id}");
        assert_eq!(rig.files_with(id), 0, "{id}");
    }
    assert_eq!(rig.files_with("chat_deleted"), 0);
    assert_eq!(rig.files_with("Where is the review?"), 0);
    assert_eq!(rig.files_with("Where did I put the blue folder?"), 0);
    // Nothing remembers the flag: the chat the phone deleted can be pushed again as a new one.
    let answer = rig.push(PHONE_CHAT, None, &FIRST);
    assert_eq!(
        answer,
        json!({ "ok": true, "format": 3, "id": PHONE_CHAT, "forked": false, "added": 3 })
    );
    assert_eq!(rig.list(), [PHONE_CHAT]);
    assert!(rig.listed_chat(PHONE_CHAT).get("deleted").is_none());
}
