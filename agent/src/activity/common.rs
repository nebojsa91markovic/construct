//! The common list of activities, one for every user: the activities of a product manager's work,
//! in groups, each with a definition. The list is data shipped with the app (`common.json`), as the
//! default dashboard document is: the agent writes it into the workspace as [`FILE`] at every
//! start, the setup session reads it there and labels the sessions with the names, and the page
//! shows each activity with its group and the group's target frequency.

use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::workspace::{Error, Workspace};

/// The file with the list, relative to the workspace.
pub const FILE: &str = "activities.json";

/// The list as the agent writes it into the workspace.
pub const TEXT: &str = include_str!("common.json");

/// A group of activities that share a target frequency.
#[derive(Debug, Deserialize)]
struct Group {
    name: String,
    /// How often the group's work is expected, as the list writes it.
    frequency: String,
    activities: Vec<Activity>,
}

/// An activity of the list; its definition is for the model that labels the sessions.
#[derive(Debug, Deserialize)]
struct Activity {
    name: String,
    #[cfg_attr(not(test), allow(dead_code))]
    definition: String,
}

#[derive(Debug, Deserialize)]
struct List {
    groups: Vec<Group>,
}

#[allow(clippy::expect_used)] // The list is a file of this build, and a test reads it.
static LIST: LazyLock<List> =
    LazyLock::new(|| serde_json::from_str(TEXT).expect("common.json is a list of activities"));

/// The names of all the activities, in the order of the file.
pub fn names() -> impl Iterator<Item = &'static str> {
    LIST.groups
        .iter()
        .flat_map(|g| g.activities.iter().map(|a| a.name.as_str()))
}

/// The list as the answer to the page gives it: one entry for each activity with its group and
/// the group's target frequency.
#[must_use]
pub fn to_json() -> Value {
    Value::Array(
        LIST.groups
            .iter()
            .flat_map(|g| {
                g.activities.iter().map(move |a| {
                    json!({
                        "name": a.name,
                        "group": g.name,
                        "frequency": g.frequency,
                    })
                })
            })
            .collect(),
    )
}

/// Writes the list into the workspace, replacing the file when it is there.
///
/// # Errors
/// The workspace refuses to write the file.
pub fn write(workspace: &Workspace) -> Result<(), Error> {
    workspace.write(FILE, TEXT)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn the_list_has_forty_five_distinct_activities_each_with_a_definition() {
        let all: Vec<&str> = names().collect();
        assert_eq!(all.len(), 45);
        let mut sorted = all.clone();
        sorted.sort_by_key(|n| n.to_lowercase());
        sorted.dedup_by_key(|n| n.to_lowercase());
        assert_eq!(sorted.len(), 45);
        assert!(LIST.groups.iter().all(|g| !g.frequency.is_empty()));
        assert!(
            LIST.groups
                .iter()
                .flat_map(|g| &g.activities)
                .all(|a| !a.definition.is_empty())
        );
    }

    #[test]
    fn the_page_gets_each_activity_with_its_group_and_frequency() {
        let list = to_json();
        let list = list.as_array().unwrap();
        assert_eq!(list.len(), 45);
        assert_eq!(list[0]["name"], "Market analysis");
        assert_eq!(list[0]["group"], "Identify the opportunity");
        assert_eq!(list[0]["frequency"], "Once");
        assert!(list[0].get("description").is_none());
        assert!(list[0].get("definition").is_none());
    }

    #[test]
    fn the_file_the_setup_reads_is_the_list_and_is_replaced_at_every_start() {
        let root = std::env::temp_dir().join(format!("cb-common-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let workspace = Workspace::open(&root).unwrap();
        workspace.write(FILE, "edited").unwrap();
        write(&workspace).unwrap();
        assert_eq!(workspace.read_whole(FILE, 1 << 20).unwrap(), TEXT);
        let _ = std::fs::remove_dir_all(&root);
    }
}
