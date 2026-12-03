//! The tasks of the Time tracker: what a session was, as the setup session names it.
//!
//! A session of several pieces of work has one task for each of them, up to [`MAX_TASKS`]; one
//! activity can hold several tasks.
//!
//! A task has a name the setup session gives from the session, a product, and an activity. The
//! activity is one of the common list the app ships; any other name is no activity. It follows
//! what the person did and never their role. The ticket and the project of a task are the ones
//! the session already has.
//!
//! The labels come in `findings.json`, in `tasks`, one entry per session. The setup session writes
//! them: the instruction in [`crate::chat::setup`] asks for them. A label is unvetted text of a
//! model that read the user's history, so it is cut and cleaned here ([`short`]) and never trusted
//! further: a name reaches the chat model in the numbers, as data. A session without a label is
//! still counted, as [`NO_ACTIVITY`] and [`NO_PRODUCT`].

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;

use super::assign::NO_TICKET;

use serde_json::Value;

/// The activity of the time spent in meetings.
pub const MEETINGS: &str = "Meetings";
/// What a report calls the time of a session with no activity given.
pub const NO_ACTIVITY: &str = "Not classified";
/// What a report calls the time of a session with no product given.
pub const NO_PRODUCT: &str = "No product";
/// What a report calls a session that has no name given.
pub const UNNAMED: &str = "Unnamed task";
/// What a report calls the time that does not belong to the epic, the story, the incoming task or
/// the meeting it is grouped by.
pub const UNASSIGNED: &str = "Unassigned";
/// The longest name or product kept, in characters.
pub const MAX_NAME: usize = 80;
/// The most tasks kept for one session.
pub const MAX_TASKS: usize = 8;

/// What the model says of a session, once checked. Empty text means it said nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Task {
    pub name: String,
    pub product: String,
    pub activity: String,
    /// The epic the work belongs to, as the session names it; empty when it names none.
    pub epic: String,
    /// The story the work belongs to; empty when the session names none.
    pub story: String,
    /// True when the model could not tell which activity the work is: the page marks it for review.
    pub unclear: bool,
}

/// The tasks of the sessions, by tool and session: one for each activity of a session.
pub type Tasks = BTreeMap<(String, String), Vec<Task>>;

/// What is taken out of a label: the control characters and the format characters (the bidirectional
/// marks and isolates, the invisible operators, the soft hyphen, the tag characters), by Unicode
/// general category. The joiners of real text, ZWJ and ZWNJ, stay.
#[allow(clippy::expect_used)] // A constant pattern.
static HIDDEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{Cc}\p{Cf}--[\u{200C}\u{200D}]]").expect("a fixed pattern"));

/// The text on one line, with the hidden characters out, cut to [`MAX_NAME`].
pub(crate) fn short(text: &str) -> String {
    // Whitespace becomes a space first, so a line break is not taken out with the controls; the
    // hidden characters go next, and the words are joined last, so no stray space is left.
    let spaced: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    let clean = HIDDEN.replace_all(&spaced, "");
    let one_line = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(MAX_NAME).collect()
}

/// The activity as the list spells it, or empty when it is none of the list.
#[must_use]
pub fn activity_of(text: &str) -> String {
    let wanted = text.trim();
    super::common::names()
        .find(|a| a.eq_ignore_ascii_case(wanted))
        .map(str::to_owned)
        .unwrap_or_default()
}

/// Whether a session's tasks hold an activity the list does not: a label made under an earlier
/// list, whose names left it. The labeller asks about such a session again.
#[must_use]
pub fn is_stale(list: &[Task]) -> bool {
    list.iter().any(|task| task.activity.is_empty())
}

/// A name written all in small letters, with a capital first letter, so `rolos` and `Rolos` are
/// one product. A name with a capital anywhere (`iPhone`, `ROLOS`) is the writer's own.
fn capitalized(name: &str) -> String {
    if name.chars().any(char::is_uppercase) {
        return name.to_owned();
    }
    let mut chars = name.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// Reads the `tasks` of the findings. An entry without a tool and a session is left out.
#[must_use]
pub fn parse(root: &Value) -> Tasks {
    let text = |entry: &Value, member: &str| {
        entry
            .get(member)
            .and_then(Value::as_str)
            .map(short)
            .unwrap_or_default()
    };
    // The keys of a session are trimmed and not shortened, so they match the ids of the store.
    let key = |entry: &Value, member: &str| {
        entry
            .get(member)
            .and_then(Value::as_str)
            .map(|s| s.trim().to_owned())
            .unwrap_or_default()
    };
    let mut tasks = Tasks::new();
    for entry in root
        .get("tasks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let (tool, session) = (key(entry, "tool"), key(entry, "session"));
        if tool.is_empty() || session.is_empty() {
            continue;
        }
        let label = text(entry, "activity");
        let activity = activity_of(&label);
        let task = Task {
            name: text(entry, "name"),
            product: capitalized(&text(entry, "product")),
            epic: text(entry, "epic"),
            story: text(entry, "story"),
            // A label that is none of the list and the types is a label the model was unsure of.
            unclear: entry.get("unclear").and_then(Value::as_bool) == Some(true)
                || (activity.is_empty() && !label.is_empty()),
            activity,
        };
        let list = tasks.entry((tool, session)).or_default();
        if list.len() < MAX_TASKS && !list.contains(&task) {
            list.push(task);
        }
    }
    tasks
}

impl Task {
    /// The activity a report groups by.
    #[must_use]
    pub fn activity_key(&self) -> &str {
        if self.activity.is_empty() {
            NO_ACTIVITY
        } else {
            &self.activity
        }
    }

    /// The product a report groups by.
    #[must_use]
    pub fn product_key(&self) -> &str {
        if self.product.is_empty() {
            NO_PRODUCT
        } else {
            &self.product
        }
    }

    /// The task a report groups by: the name, the product and the ticket, as
    /// `name · product · ticket`, with [`UNNAMED`], [`NO_PRODUCT`] and [`NO_TICKET`] for what is
    /// missing.
    #[must_use]
    pub fn key(&self, ticket: &str) -> String {
        let ticket = if ticket.is_empty() { NO_TICKET } else { ticket };
        format!("{} · {} · {ticket}", self.name_key(), self.product_key())
    }

    /// The epic a report groups by, [`UNASSIGNED`] when the work has none.
    #[must_use]
    pub fn epic_key(&self) -> &str {
        if self.epic.is_empty() {
            UNASSIGNED
        } else {
            &self.epic
        }
    }

    /// The story a report groups by, [`UNASSIGNED`] when the work has none.
    #[must_use]
    pub fn story_key(&self) -> &str {
        if self.story.is_empty() {
            UNASSIGNED
        } else {
            &self.story
        }
    }

    /// The incoming task a report groups by: the name of an urgent request's work, and
    /// [`UNASSIGNED`] for any other.
    #[must_use]
    pub fn incoming_key(&self) -> &str {
        if self.activity == super::urgent::ACTIVITY {
            self.name_key()
        } else {
            UNASSIGNED
        }
    }

    /// The meeting a report groups by: the name of a meeting's work, and [`UNASSIGNED`] for any
    /// other.
    #[must_use]
    pub fn meeting_key(&self) -> &str {
        if self.activity == MEETINGS {
            self.name_key()
        } else {
            UNASSIGNED
        }
    }

    /// The name a report groups by.
    #[must_use]
    pub fn name_key(&self) -> &str {
        if self.name.is_empty() {
            UNNAMED
        } else {
            &self.name
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_setup_instruction_names_the_list_and_the_tasks() {
        let instruction = crate::chat::setup::INSTRUCTION;
        assert!(instruction.contains("`tasks`"));
        assert!(instruction.contains(crate::activity::common::FILE));
    }

    #[test]
    fn a_name_of_the_old_types_that_left_the_list_is_no_activity() {
        assert_eq!(activity_of("development"), "Development");
        assert_eq!(activity_of("Meetings"), MEETINGS);
        assert_eq!(activity_of("Planning"), "");
        assert_eq!(activity_of("Documentation"), "");
        assert_eq!(activity_of("Communication"), "");
    }

    #[test]
    fn a_session_keeps_each_distinct_task_up_to_the_cap() {
        let entry = |name: &str| json!({ "tool": "t", "session": "s", "name": name, "activity": "Development" });
        let same = parse(&json!({ "tasks": [entry("a"), entry("a"), entry("b")] }));
        let key = ("t".to_owned(), "s".to_owned());
        assert_eq!(same[&key].len(), 2);
        let many: Vec<Value> = (0..20).map(|i| entry(&format!("task {i}"))).collect();
        let capped = parse(&json!({ "tasks": many }));
        assert_eq!(capped[&key].len(), MAX_TASKS);
        assert_eq!(capped[&key][0].name, "task 0");
    }

    #[test]
    fn a_product_in_small_letters_starts_with_a_capital() {
        let product = |p: &str| {
            parse(&json!({ "tasks": [
                { "tool": "t", "session": "s", "name": "n", "product": p, "activity": "Development" }
            ]}))[&("t".to_owned(), "s".to_owned())][0]
                .product
                .clone()
        };
        assert_eq!(product("rolos"), "Rolos");
        assert_eq!(product("Rolos"), "Rolos");
        assert_eq!(product("iPhone"), "iPhone");
        assert_eq!(product("my app"), "My app");
        assert_eq!(product(""), "");
    }

    #[test]
    fn a_label_is_checked_and_kept_short() {
        let long = "x".repeat(300);
        assert_eq!(short("a \u{200B} b"), "a b");
        assert_eq!(short("\u{200B} x \u{200B}"), "x");
        assert_eq!(short("a\u{202E}b\u{0007}c\u{200B}"), "abc");
        // Format characters a hand-made list misses: Arabic letter mark, invisible operators, soft
        // hyphen and a tag character. A joiner of real text stays.
        assert_eq!(
            short("a\u{061C}b\u{2060}c\u{2064}d\u{00AD}e\u{E0041}f"),
            "abcdef"
        );
        assert_eq!(
            short("\u{0915}\u{094D}\u{200D}\u{0937}"),
            "\u{0915}\u{094D}\u{200D}\u{0937}"
        );
        let tasks = parse(&json!({ "tasks": [
            { "tool": "claude", "session": "a", "name": "Size the\nmarket", "product": "Atlas",
              "activity": "market ANALYSIS" },
            { "tool": "claude", "session": "a", "name": "Look at rivals",
              "activity": "Competitive landscape review", "unclear": true },
            { "tool": "claude", "session": "b", "name": long, "activity": "Plumbing" },
            { "session": "c", "name": "no tool" },
        ]}));
        assert_eq!(tasks.len(), 2);
        let both = &tasks[&("claude".to_owned(), "a".to_owned())];
        assert_eq!(both.len(), 2);
        let a = &both[0];
        assert_eq!(a.name, "Size the market");
        assert_eq!(a.activity, "Market analysis");
        assert!(!a.unclear);
        assert_eq!(both[1].activity, "Competitive landscape review");
        assert!(both[1].unclear);
        let b = &tasks[&("claude".to_owned(), "b".to_owned())][0];
        // A label that is none of the list and the types is not trusted: it waits for a review.
        assert!(b.unclear);
        assert_eq!(b.name.chars().count(), MAX_NAME);
        assert_eq!(b.activity_key(), NO_ACTIVITY);
        assert_eq!(b.product_key(), NO_PRODUCT);
        assert_eq!(
            b.key(""),
            format!("{} · No product · {NO_TICKET}", "x".repeat(MAX_NAME))
        );
        assert_eq!(
            Task::default().key("AT-1"),
            "Unnamed task · No product · AT-1"
        );
    }
}
