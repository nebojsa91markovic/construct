//! The activities the person forgot in Memory, and the sessions they were forgotten for.
//!
//! Forgetting an activity takes its name off the tasks the Time tracker counts today; the time of
//! those tasks stays, and shows as not classified. What is kept is the sessions that had the
//! activity then, in `forgotten.json` of the workspace, so a later session that is labelled with
//! the activity again counts under it as before, and a recount of the old ones does not bring it
//! back.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::tasks::NO_ACTIVITY;
use crate::dashboard_document::MAX_BYTES;
use crate::workspace::{Error, Workspace};

/// The file of the forgotten activities in the workspace.
pub const FORGOTTEN_FILE: &str = "forgotten.json";

/// One session's task label that was forgotten: the tool, the session and the activity in lower
/// case, which is how the names are compared.
type Entry = (String, String, String);

/// The task labels forgotten, by tool, session and activity.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Forgotten(BTreeSet<Entry>);

impl Forgotten {
    /// Reads the file's text: nothing for an empty text, and `None` for text that is not what
    /// this writes, so a damaged file is not taken for an empty one.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if text.trim().is_empty() {
            return Some(Self::default());
        }
        let root = serde_json::from_str::<Value>(text).ok()?;
        let list = root.get("forgotten")?.as_array()?;
        let field = |entry: &Value, name: &str| {
            entry
                .get(name)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_default()
        };
        Some(Self(
            list.iter()
                .map(|e| {
                    (
                        field(e, "tool"),
                        field(e, "session"),
                        field(e, "activity").to_lowercase(),
                    )
                })
                .filter(|(tool, session, activity)| {
                    !tool.is_empty() && !session.is_empty() && !activity.is_empty()
                })
                .collect(),
        ))
    }

    /// Reads the file of the workspace: nothing when it is missing.
    ///
    /// # Errors
    /// The file cannot be read or is not what this writes; it is then left as it is.
    pub fn load(workspace: &Workspace) -> Result<Self, String> {
        match workspace.read_whole(FORGOTTEN_FILE, MAX_BYTES) {
            Ok(text) => Self::parse(&text)
                .ok_or_else(|| "the forgotten activities are not readable".to_owned()),
            Err(Error::NotFound) => Ok(Self::default()),
            Err(_) => Err("the forgotten activities could not be read".to_owned()),
        }
    }

    /// Writes the file of the workspace.
    ///
    /// # Errors
    /// The list is too long for the file, or the file cannot be saved.
    pub fn save(&self, workspace: &Workspace) -> Result<(), String> {
        let text = self.text();
        if text.len() as u64 > MAX_BYTES {
            return Err("too many activities were forgotten".to_owned());
        }
        workspace
            .write(FORGOTTEN_FILE, &text)
            .map_err(|_| "the forgotten activities could not be saved".to_owned())
    }

    /// How many entries the list may hold before [`Forgotten::prune`] drops any.
    pub const PRUNE_ABOVE: usize = 5_000;

    /// Once the list is long, drops what was forgotten for the sessions `keep` says no to, so it
    /// does not grow without end. A short list is left whole: the sessions the agent knows of can
    /// be missing for a while (a findings or labels file that cannot be used), and what was
    /// forgotten must not be lost then.
    pub fn prune(&mut self, keep: impl Fn(&str, &str) -> bool) {
        if self.0.len() > Self::PRUNE_ABOVE {
            self.0.retain(|(tool, session, _)| keep(tool, session));
        }
    }

    /// The text of the file.
    #[must_use]
    pub fn text(&self) -> String {
        let list: Vec<Value> = self
            .0
            .iter()
            .map(|(tool, session, activity)| {
                json!({ "tool": tool, "session": session, "activity": activity })
            })
            .collect();
        json!({ "forgotten": list }).to_string()
    }

    /// Forgets `activity` for these sessions.
    pub fn add(&mut self, activity: &str, sessions: impl IntoIterator<Item = (String, String)>) {
        let activity = activity.to_lowercase();
        self.0.extend(
            sessions
                .into_iter()
                .map(|(tool, session)| (tool, session, activity.clone())),
        );
    }

    /// Whether the activity of this session's task was forgotten.
    #[must_use]
    pub fn has(&self, tool: &str, session: &str, activity: &str) -> bool {
        !activity.is_empty()
            && self
                .0
                .contains(&(tool.to_owned(), session.to_owned(), activity.to_lowercase()))
    }

    /// Whether `name` is an activity that can be forgotten: the label for the time that has none
    /// is not one.
    #[must_use]
    pub fn can_forget(name: &str) -> bool {
        let name = name.trim();
        !name.is_empty() && !name.eq_ignore_ascii_case(NO_ACTIVITY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forgotten_come_back_from_their_text_by_the_letters_in_any_case() {
        let mut forgotten = Forgotten::default();
        forgotten.add("Market analysis", [("claude".to_owned(), "s1".to_owned())]);
        let again = Forgotten::parse(&forgotten.text()).unwrap();
        assert_eq!(again, forgotten);
        assert!(again.has("claude", "s1", "MARKET ANALYSIS"));
        assert!(!again.has("claude", "s2", "Market analysis"));
        assert!(!again.has("claude", "s1", ""));
        // A damaged file is not an empty one, and an empty one is.
        assert_eq!(Forgotten::parse("not json"), None);
        assert_eq!(Forgotten::parse(r#"{"other": []}"#), None);
        assert_eq!(Forgotten::parse(""), Some(Forgotten::default()));
        // A short list is kept whole; a long one drops the sessions that are gone.
        forgotten.prune(|_, _| false);
        assert!(forgotten.has("claude", "s1", "Market analysis"));
        forgotten.add(
            "Roadmap planning",
            (0..=Forgotten::PRUNE_ABOVE).map(|n| ("claude".to_owned(), format!("n{n}"))),
        );
        forgotten.prune(|_, session| session == "s1");
        assert!(forgotten.has("claude", "s1", "Market analysis"));
        assert!(!forgotten.has("claude", "n7", "Roadmap planning"));
    }

    #[test]
    fn the_label_for_time_without_an_activity_cannot_be_forgotten() {
        assert!(!Forgotten::can_forget("not classified"));
        assert!(!Forgotten::can_forget("  "));
        assert!(Forgotten::can_forget("Development"));
    }
}
