//! What a PM uploads through the chat: a meeting transcript, a chat or an e-mail thread, with the
//! day it is from. It counts like a session: the records it makes are kept as the source
//! [`SOURCE`], so the store and the time rules treat them as they treat the records of a tool.
//! `memory-erase` removes them through [`super::urgent::Urgent`], which owns the source's folder.
//!
//! The time comes from the clock times in the text (`10:32 Anna: ...`, `[10:40] ...`), one turn
//! for each time at the start of a line, so a long pause ends a block as it does in a session. A
//! text with no times counts only when the PM says when it started and how long it lasted;
//! otherwise [`turns`] refuses and the model asks. The text of an upload is kept in the agent, in
//! the record files, and nowhere else.

use std::sync::LazyLock;

use chrono::{NaiveDate, NaiveTime, TimeZone};
use connectors::{Author, Mark, Record, Role, Turn};
use regex::Regex;

/// The source the records of uploads are kept in.
pub const SOURCE: &str = "upload";
/// The most bytes of one upload.
pub const MAX_BYTES: usize = 400_000;
/// The most minutes an upload given by a start and a length may last.
pub const MAX_MINUTES: u32 = 12 * 60;
/// The gap between the marks of an upload given by a start and a length, in minutes: a pause the
/// rules join.
const STEP: u32 = 5;
/// The most turns one upload makes.
const MAX_TURNS: usize = 5000;

/// What the upload is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Transcript,
    Chat,
    Email,
}

impl Kind {
    /// The kind a name spells, in any case.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "transcript" => Some(Self::Transcript),
            "chat" => Some(Self::Chat),
            "email" | "e-mail" => Some(Self::Email),
            _ => None,
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Transcript => "transcript",
            Self::Chat => "chat",
            Self::Email => "email",
        }
    }

    /// The activity the Time tracker gives the time of an upload of this kind; none for a chat or
    /// an e-mail, whose time counts as not classified.
    #[must_use]
    pub fn activity(self) -> &'static str {
        match self {
            Self::Transcript => super::tasks::MEETINGS,
            Self::Chat | Self::Email => "",
        }
    }

    /// The task name of an upload of this kind.
    #[must_use]
    pub fn task_name(self) -> &'static str {
        match self {
            Self::Transcript => "Uploaded transcripts",
            Self::Chat => "Uploaded chats",
            Self::Email => "Uploaded e-mails",
        }
    }
}

/// Why an upload makes no time; every reason is plain text for the PM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    Empty,
    TooLong,
    BadDate,
    BadStart,
    BadMinutes,
    /// The text has no times and the PM gave no start and length: the model asks.
    NoTimes,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Empty => "the text is empty",
            Self::TooLong => "the text is too long to take in one upload; split it",
            Self::BadDate => "the date must be written as YYYY-MM-DD",
            Self::BadStart => "the start must be written as HH:MM, 24 hours",
            Self::BadMinutes => "the length must be between 1 and 720 minutes",
            Self::NoTimes => {
                "nothing was added: the text has no clock times and no start and length were \
                 given. Ask the PM when it started and how long it lasted, then upload it again \
                 with `start` and `minutes`"
            }
        })
    }
}

/// An upload as the PM gave it.
#[derive(Clone, Debug)]
pub struct Upload<'a> {
    pub kind: Kind,
    /// `YYYY-MM-DD`, in the zone of this computer.
    pub date: &'a str,
    pub text: &'a str,
    /// `HH:MM` and a length, for a text without clock times.
    pub start: Option<&'a str>,
    pub minutes: Option<u32>,
}

/// A time at the start of a line, with the marks that open a line of a transcript before it.
#[allow(clippy::expect_used)] // A constant pattern.
static STAMP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^[\s>*_\-\[(]*([01]?[0-9]|2[0-3]):([0-5][0-9])(?::[0-5][0-9])?(?:\s|\]|\)|$|[*_-])",
    )
    .expect("a fixed pattern")
});

/// The id of the session of an upload: the same upload again is the same session, so it counts
/// once.
#[must_use]
pub fn session_id(upload: &Upload<'_>) -> String {
    let hash = crate::records::fnv(&[upload.kind.name(), upload.date, upload.text]);
    format!("{}-{hash:016x}", upload.kind.name())
}

fn utc<Tz: TimeZone>(zone: &Tz, date: NaiveDate, minute: u32) -> Option<String> {
    let time = NaiveTime::from_hms_opt(minute / 60, minute % 60, 0)?;
    let local = zone.from_local_datetime(&date.and_time(time)).earliest()?;
    Some(local.to_utc().format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

fn clock(text: &str) -> Option<u32> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60 && text.trim().len() <= 5).then_some(h * 60 + m)
}

/// The records an upload makes, for the session `id`, with times in UTC. The zone is the one the
/// PM's clock times are in.
///
/// # Errors
/// The reason the upload makes none, in [`Refused`].
pub fn turns<Tz: TimeZone>(
    upload: &Upload<'_>,
    id: &str,
    zone: &Tz,
) -> Result<Vec<Record>, Refused> {
    if upload.text.trim().is_empty() {
        return Err(Refused::Empty);
    }
    if upload.text.len() > MAX_BYTES {
        return Err(Refused::TooLong);
    }
    let date =
        NaiveDate::parse_from_str(upload.date.trim(), "%Y-%m-%d").map_err(|_| Refused::BadDate)?;
    let folder = format!("uploads/{}", upload.kind.name());
    let turn = |time: String, text: &str| {
        Record::Turn(Turn {
            tool: SOURCE.to_owned(),
            session: id.to_owned(),
            time,
            folder: folder.clone(),
            branch: String::new(),
            role: Role::User,
            author: Author::Person,
            text: text.to_owned(),
            tools: Vec::new(),
        })
    };
    let mark = |time: String| {
        Record::Mark(Mark {
            tool: SOURCE.to_owned(),
            session: id.to_owned(),
            time,
            folder: folder.clone(),
            branch: String::new(),
            tools: Vec::new(),
        })
    };
    // The times at the start of a line, each with the lines up to the next one.
    let mut stamped: Vec<(u32, String)> = Vec::new();
    for line in upload.text.lines() {
        if let Some(found) = STAMP.captures(line) {
            let at =
                found[1].parse::<u32>().unwrap_or(0) * 60 + found[2].parse::<u32>().unwrap_or(0);
            stamped.push((at, line.to_owned()));
        } else if let Some((_, text)) = stamped.last_mut() {
            text.push('\n');
            text.push_str(line);
        }
    }
    let mut records = Vec::new();
    if stamped.is_empty() {
        let (Some(start), Some(minutes)) = (upload.start, upload.minutes) else {
            return Err(Refused::NoTimes);
        };
        let start = clock(start).ok_or(Refused::BadStart)?;
        if !(1..=MAX_MINUTES).contains(&minutes) {
            return Err(Refused::BadMinutes);
        }
        let at = |minute: u32| utc(zone, date, minute).ok_or(Refused::BadStart);
        records.push(turn(at(start)?, upload.text));
        // A mark every few minutes keeps the block whole, and one on the last minute gives its
        // length: the minutes from the first to the last, both counted, are the length given.
        let last = start + minutes - 1;
        let mut offset = STEP;
        while start + offset < last {
            records.push(mark(at(start + offset)?));
            offset += STEP;
        }
        if minutes > 1 {
            records.push(mark(at(last)?));
        }
    } else {
        stamped.truncate(MAX_TURNS);
        for (minute, text) in &stamped {
            records.push(turn(
                utc(zone, date, *minute).ok_or(Refused::BadStart)?,
                text,
            ));
        }
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    fn upload(text: &str) -> Upload<'_> {
        Upload {
            kind: Kind::Transcript,
            date: "2026-11-12",
            text,
            start: None,
            minutes: None,
        }
    }

    #[test]
    fn a_transcript_makes_a_turn_for_each_time_at_the_start_of_a_line() {
        let text =
            "# Weekly\n10:00 Anna: hello\nmore of it\n[10:04] Bo: yes\n**10:30** Anna: later";
        let records = turns(&upload(text), "t", &Utc).unwrap();
        let times: Vec<&str> = records.iter().map(Record::time).collect();
        assert_eq!(
            times,
            [
                "2026-11-12T10:00:00Z",
                "2026-11-12T10:04:00Z",
                "2026-11-12T10:30:00Z"
            ]
        );
        let Record::Turn(first) = &records[0] else {
            panic!("a turn")
        };
        assert!(first.text.ends_with("more of it"));
        assert_eq!(first.author, Author::Person);
    }

    #[test]
    fn a_text_without_times_needs_a_start_and_a_length() {
        assert_eq!(turns(&upload("no times"), "t", &Utc), Err(Refused::NoTimes));
        let given = Upload {
            start: Some("09:15"),
            minutes: Some(12),
            ..upload("no times")
        };
        let records = turns(&given, "t", &Utc).unwrap();
        assert_eq!(records.first().unwrap().time(), "2026-11-12T09:15:00Z");
        assert_eq!(records.last().unwrap().time(), "2026-11-12T09:26:00Z");
        let bad = Upload {
            minutes: Some(0),
            ..given.clone()
        };
        assert_eq!(turns(&bad, "t", &Utc), Err(Refused::BadMinutes));
        let bad = Upload {
            start: Some("25:00"),
            ..given
        };
        assert_eq!(turns(&bad, "t", &Utc), Err(Refused::BadStart));
    }

    #[test]
    fn the_zone_moves_the_times_and_the_same_upload_has_the_same_id() {
        let zone = chrono::FixedOffset::east_opt(4 * 3600).unwrap();
        let records = turns(&upload("10:00 a"), "t", &zone).unwrap();
        assert_eq!(records[0].time(), "2026-11-12T06:00:00Z");
        assert_eq!(session_id(&upload("x")), session_id(&upload("x")));
        assert_ne!(session_id(&upload("x")), session_id(&upload("y")));
        assert_eq!(
            turns(
                &Upload {
                    date: "12.11",
                    ..upload("10:00 a")
                },
                "t",
                &Utc
            ),
            Err(Refused::BadDate)
        );
        assert_eq!(turns(&upload("  "), "t", &Utc), Err(Refused::Empty));
    }
}
