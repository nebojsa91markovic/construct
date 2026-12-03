//! The conversations a paired phone sends to the computer.
//!
//! A phone sends the turns it wrote, in a conversation it started or in one that it copied from the
//! computer. They are stored in the chat's own records, through the file store the chat answers
//! with, so `chat-list` and `chat-get` show them, the facts are learned from them and their time is
//! counted, as for the turns of the chat itself. A turn keeps the time the phone gave it and the
//! conversation keeps the phone's id. The times of the phone and of the computer are never compared:
//! the records are in the order they were stored, and a turn is found by the time it carries.
//!
//! **What the phone had seen.** A push says `seen`: the time of the last item of the conversation
//! that the phone knows the computer has (one it copied from the computer, or one it pushed before).
//! The records the computer holds after that item are what the phone has not seen. When there are
//! none, the turns are stored after the last record. When there are some, both sides wrote after
//! `seen`, and the phone's turns do not go into the computer's conversation, which is left as it
//! is: the earlier part (up to `seen`) and the phone's turns are stored as a new conversation, the
//! fork, and the phone is told its id. The id of a fork is made from what the push says, so a push
//! that is sent again makes no second fork.
//!
//! A push whose turns are all stored already, in order and right after `seen`, adds nothing, whatever
//! has been stored after them since.
//!
//! **Deleted conversations.** A conversation that was deleted, on either side, keeps its records
//! and a mark that it was deleted (see `chat_core::handoff::deleted_at`). A push for it stores
//! nothing and says it was deleted, so a later sync never brings it back, and its turns are not
//! counted or learned from a second time. A push whose fork was deleted does not make the fork
//! again. A delete from the phone marks the conversation the same way.

use std::collections::HashSet;
use std::io;

use chat_core::handoff;
use connectors::{Author, Record, Role, ToolCall, ToolResult, Turn};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{Chat, SOURCE};
use crate::records::{FileSink, Sink, turn_key};
use crate::sync::lock;

/// The origin of a conversation the computer started: it has no marker.
pub const COMPUTER: &str = "computer";
/// The origin of a conversation the phone started.
pub const PHONE: &str = "phone";
/// The origin of a fork: the computer's conversation, continued on the phone.
pub const CONTINUED: &str = "continued";

/// The most turns of one push.
pub const MAX_TURNS: usize = 200;

/// One turn the phone wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhoneTurn {
    pub role: Role,
    /// RFC 3339, UTC, as the phone has it.
    pub time: String,
    pub text: String,
}

/// What a phone sends for one conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Push {
    /// The phone's id of the conversation: a lower case, hyphenated UUID.
    pub id: String,
    /// The time of the last item of the conversation the phone knows the computer has; `None` for
    /// a conversation of which the phone has seen nothing from the computer.
    pub seen: Option<String>,
    /// The turns, in the order the phone wrote them.
    pub turns: Vec<PhoneTurn>,
}

/// What became of a push.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    /// The conversation the turns are in: the phone's own id, or that of the fork.
    pub id: String,
    pub forked: bool,
    /// How many turns were stored now; turns that were stored before are not counted.
    pub added: usize,
    /// The conversation `id` was deleted on the computer: nothing was stored, and the phone is to
    /// drop it.
    pub deleted: bool,
}

/// Only the canonical form (lower case, hyphenated) is accepted, as for the chat's own ids.
#[must_use]
pub fn valid_id(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|u| u.hyphenated().to_string() == id)
}

/// Where the conversation in `records` was started: [`PHONE`], [`CONTINUED`] or [`COMPUTER`].
#[must_use]
pub fn origin_of(records: &[Record]) -> &'static str {
    records
        .iter()
        .find_map(|r| match r {
            Record::ToolCall(c) if c.name == handoff::ORIGIN => {
                let value: Value = serde_json::from_str(&c.arguments).ok()?;
                match value.get("origin").and_then(Value::as_str) {
                    Some(PHONE) => Some(PHONE),
                    Some(CONTINUED) => Some(CONTINUED),
                    _ => None,
                }
            }
            _ => None,
        })
        .unwrap_or(COMPUTER)
}

/// What a phone sees of a conversation: the turns and the calls of tools it is shown.
fn visible(record: &Record) -> bool {
    match record {
        Record::Turn(_) => true,
        Record::ToolCall(c) => !handoff::hidden(&c.name),
        Record::ToolResult(_) | Record::Mark(_) => false,
    }
}

fn turn_of(id: &str, turn: &PhoneTurn) -> Turn {
    Turn {
        tool: SOURCE.into(),
        session: id.into(),
        time: turn.time.clone(),
        folder: String::new(),
        branch: String::new(),
        role: turn.role,
        author: Author::Unknown,
        text: turn.text.clone(),
        tools: Vec::new(),
    }
}

/// How many of the turns are stored, in order, at the start of `unseen`.
fn stored_prefix(unseen: &[&Record], turns: &[Turn]) -> usize {
    unseen
        .iter()
        .zip(turns)
        .take_while(
            |(record, turn)| matches!(record, Record::Turn(t) if turn_key(t) == turn_key(turn)),
        )
        .count()
}

/// The id of the fork a push makes: the same for the same push, another for any other.
fn fork_id(push: &Push) -> Option<String> {
    let first = push.turns.first()?;
    let role = match first.role {
        Role::User => "user",
        Role::Assistant => "assistant",
    };
    let mut hash = Sha256::new();
    for part in [
        "fork",
        &push.id,
        push.seen.as_deref().unwrap_or(""),
        &first.time,
        role,
        &first.text,
    ] {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part.as_bytes());
    }
    let text = hex::encode(hash.finalize());
    Uuid::parse_str(text.get(..32)?)
        .ok()
        .map(|u| u.hyphenated().to_string())
}

/// `record` as part of the conversation `id`.
fn moved(record: &Record, id: &str) -> Record {
    let mut record = record.clone();
    match &mut record {
        Record::Turn(r) => r.session = id.into(),
        Record::ToolCall(r) => r.session = id.into(),
        Record::ToolResult(r) => r.session = id.into(),
        Record::Mark(r) => r.session = id.into(),
    }
    record
}

/// The hidden call, and its result, that say where the conversation `id` was started.
fn origin_records(id: &str, time: &str, origin: &str) -> [Record; 2] {
    let call_id = "call_origin".to_owned();
    [
        Record::ToolCall(ToolCall {
            tool: SOURCE.into(),
            session: id.into(),
            time: time.into(),
            call_id: call_id.clone(),
            name: handoff::ORIGIN.into(),
            arguments: json!({ "origin": origin }).to_string(),
        }),
        Record::ToolResult(ToolResult {
            tool: SOURCE.into(),
            session: id.into(),
            time: time.into(),
            call_id,
            text: handoff::ORIGIN_RESULT.into(),
        }),
    ]
}

/// The turns and the calls of the earlier part of a conversation, as the fork keeps them: the
/// results of the calls it keeps, and nothing hidden (the facts of the moment, the marker of a
/// session of Claude Code, which has not seen the fork).
fn earlier_part(records: &[Record]) -> Vec<&Record> {
    let calls: HashSet<&str> = records
        .iter()
        .filter_map(|r| match r {
            Record::ToolCall(c) if !handoff::hidden(&c.name) => Some(c.call_id.as_str()),
            _ => None,
        })
        .collect();
    records
        .iter()
        .filter(|r| match r {
            Record::Turn(_) => true,
            Record::ToolCall(c) => !handoff::hidden(&c.name),
            Record::ToolResult(t) => calls.contains(t.call_id.as_str()),
            Record::Mark(_) => false,
        })
        .collect()
}

/// Writes a conversation the phone's turns go into: its origin when it has none yet, the part
/// earlier than the phone's turns when it is a fork (copied: nobody is told of it), and the turns
/// (told to the observer and the recorder, as the chat's own are). Answers how many turns were
/// stored now.
fn write_all(
    sink: &mut FileSink,
    target: &str,
    origin: Option<&str>,
    earlier: &[&Record],
    turns: &[Turn],
) -> io::Result<usize> {
    if let Some(origin) = origin {
        let time = earlier
            .first()
            .map(|r| r.time())
            .or_else(|| turns.first().map(|t| t.time.as_str()))
            .unwrap_or_default();
        for record in origin_records(target, time, origin) {
            sink.copy(&record)?;
        }
    }
    for record in earlier {
        sink.copy(&moved(record, target))?;
    }
    let mut added = 0;
    for turn in turns {
        let turn = Turn {
            session: target.into(),
            ..turn.clone()
        };
        if sink.append(&Record::Turn(turn))? {
            added += 1;
        }
    }
    sink.flush_session(SOURCE, target)?;
    Ok(added)
}

impl Chat {
    /// Stores the turns a phone sent into the chat's records, or into a fork of the conversation
    /// when both sides have written since the phone last saw it (see the module).
    ///
    /// # Errors
    /// With a fixed reason when the id is not a conversation id, there is no turn, or the records
    /// cannot be read or written.
    pub fn take_from_phone(&self, push: &Push) -> Result<Taken, &'static str> {
        if !valid_id(&push.id) || push.turns.is_empty() {
            return Err("invalid chat");
        }
        let turns: Vec<Turn> = push.turns.iter().map(|t| turn_of(&push.id, t)).collect();
        // The whole of it under the lock of the store: a message of the person that is stored
        // meanwhile is either seen by the check or stored after the turns.
        let mut sink = lock(&self.sink);
        let stored = sink
            .read_session(SOURCE, &push.id)
            .map_err(|_| "cannot read")?;
        // A deleted conversation takes nothing, so that no turn of it is counted or learned
        // from a second time and the conversation does not come back.
        if handoff::deleted_at(&stored).is_some() {
            return Ok(Taken {
                id: push.id.clone(),
                forked: false,
                added: 0,
                deleted: true,
            });
        }
        let seen = push
            .seen
            .as_deref()
            .and_then(|time| stored.iter().position(|r| visible(r) && r.time() == time));
        let from = seen.map_or(0, |at| at + 1);
        let unseen: Vec<&Record> = stored[from..].iter().filter(|r| visible(r)).collect();
        let matched = stored_prefix(&unseen, &turns);
        if matched == turns.len() {
            return Ok(Taken {
                id: push.id.clone(),
                forked: false,
                added: 0,
                deleted: false,
            });
        }
        let forked = unseen.len() > matched;
        let taken = if forked {
            let id = fork_id(push).ok_or("invalid chat")?;
            // A push that is sent again after its fork was deleted does not make the fork again.
            let fork = sink.read_session(SOURCE, &id).map_err(|_| "cannot read")?;
            if handoff::deleted_at(&fork).is_some() {
                return Ok(Taken {
                    id,
                    forked,
                    added: 0,
                    deleted: true,
                });
            }
            let earlier = earlier_part(&stored[..from]);
            let added = write_all(&mut sink, &id, Some(CONTINUED), &earlier, &turns);
            added.map(|added| Taken {
                id,
                forked,
                added,
                deleted: false,
            })
        } else {
            let started = stored.iter().all(|r| !visible(r)).then_some(PHONE);
            let added = write_all(&mut sink, &push.id, started, &[], &turns);
            added.map(|added| Taken {
                id: push.id.clone(),
                forked,
                added,
                deleted: false,
            })
        };
        taken.map_err(|_| "cannot save")
    }

    /// Deletes the conversation `id` softly, as the person did on the phone at `time` (UTC RFC 3339
    /// with a `Z`): its records stay, with the mark that it was deleted. A conversation that is not
    /// here is marked as well, so that what the phone sends of it later is refused. `Ok(false)` when
    /// it was deleted already.
    ///
    /// # Errors
    /// With a fixed reason: `invalid chat` for an id that is none, `busy` while an answer of the
    /// conversation runs, `cannot delete` when the mark cannot be stored.
    pub fn delete_from_phone(&self, id: &str, time: &str) -> Result<bool, &'static str> {
        if !valid_id(id) {
            return Err("invalid chat");
        }
        self.core.soft_delete(id, time)
    }
}
