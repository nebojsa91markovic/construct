//! What the setup session found out about the user's work, as far as it changes how a session is
//! assigned: which folder belongs to which project of which tracker, and the groupings that suit
//! their work. With nothing found, a session is assigned by the plain rules of [`assign`].
//!
//! * An id still has to look like an id to [`assign`] (capital letters, a dash, digits, and not a
//!   word such as `ISO`). Of those, a session in a folder tied to a tracker takes the ids whose
//!   key is a project of that tracker; an id whose key belongs to another tracker is left out.
//! * A folder is tied to a project by a name in the `folders` of a mapping, or, when a mapping
//!   names no folder, by the name of the repository (the first such mapping wins). A name matches
//!   the end of the folder path, whole parts only, so a subfolder of a tied folder is not tied.
//! * A session belongs to the first grouping that lists its project (by the key, the label or
//!   the folder name).

use std::collections::BTreeSet;

use serde_json::Value;

use super::assign;

/// What a report calls the sessions that belong to no grouping.
pub const NO_GROUP: &str = "No group";

/// A project of a tracker and the folders that belong to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mapping {
    pub tracker: String,
    pub project: String,
    pub repository: String,
    pub folders: Vec<String>,
}

/// A task tracker the person works with: where its tickets can be opened.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tracker {
    pub name: String,
    pub kind: String,
    /// The address of the tracker, empty when the files did not show one.
    pub url: String,
}

/// A named set of projects that belong together: the work of one client, one course, one topic.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Collection {
    pub name: String,
    pub projects: Vec<String>,
}

/// What the setup found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Findings {
    trackers: Vec<Tracker>,
    mappings: Vec<Mapping>,
    collections: Vec<Collection>,
    tasks: super::tasks::Tasks,
}

/// What the findings say about one session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Assigned {
    /// The project of the session: its working folder without a worktree ending.
    pub project: String,
    /// The ticket, empty when the session has none.
    pub ticket: String,
    /// What a report calls the project of the tracker the folder is tied to, empty when it is
    /// tied to none.
    pub area: String,
    /// The grouping the session belongs to, empty when it belongs to none.
    pub collection: String,
}

pub(crate) fn text(value: &Value, member: &str) -> String {
    value
        .get(member)
        .and_then(Value::as_str)
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

pub(crate) fn list(value: &Value, member: &str) -> Vec<String> {
    value
        .get(member)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// The address of a tracker as the links are made from it: a web address with no credentials,
/// query or fragment, without a trailing `/` or the `.git` of a repository. Empty for anything else.
fn web_address(address: &str) -> String {
    let Ok(mut url) = url::Url::parse(address) else {
        return String::new();
    };
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return String::new();
    }
    url.set_query(None);
    url.set_fragment(None);
    let path = url.path().trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path).to_owned();
    url.set_path(&path);
    url.as_str().trim_end_matches('/').to_owned()
}

/// A path with `\` read as `/`, without a trailing separator.
fn normalized(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_owned()
}

/// Whether `name` is the end of `path`, whole parts only: `shop` and `team/shop` end
/// `/w/team/shop`, `hop` does not.
fn ends_with_parts(path: &str, name: &str) -> bool {
    let name = normalized(name);
    let name = name.trim_start_matches('/');
    !name.is_empty()
        && (path == name
            || path
                .strip_suffix(name)
                .is_some_and(|rest| rest.ends_with('/')))
}

/// The name of a repository in its address: `git@host:team/shop.git` is `shop`.
fn repository_name(address: &str) -> &str {
    let name = address.trim_end_matches('/');
    let name = name.rsplit(['/', ':']).next().unwrap_or(name);
    name.strip_suffix(".git").unwrap_or(name)
}

impl Findings {
    /// The findings in the text of `findings.json`, or `None` when it is not a JSON object, for
    /// example a file that is half written. An entry that is not what it should be is left out
    /// and the rest is used.
    #[must_use]
    pub fn try_parse(source: &str) -> Option<Self> {
        let root = serde_json::from_str::<Value>(source).ok()?;
        root.is_object().then_some(())?;
        let items = |member: &str| -> Vec<Value> {
            root.get(member)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        let mappings = items("mappings")
            .iter()
            .map(|m| Mapping {
                tracker: text(m, "tracker"),
                project: text(m, "project"),
                repository: text(m, "repository"),
                folders: list(m, "folders"),
            })
            // A mapping with no project ties nothing to a tracker.
            .filter(|m| !m.project.is_empty())
            .collect();
        let trackers = items("trackers")
            .iter()
            .map(|t| Tracker {
                name: text(t, "name"),
                kind: text(t, "kind"),
                url: web_address(&text(t, "url")),
            })
            .filter(|t| !t.name.is_empty())
            .collect();
        let collections = items("groupings")
            .iter()
            .map(|g| Collection {
                name: text(g, "name"),
                projects: list(g, "projects"),
            })
            .filter(|g| !g.name.is_empty())
            .collect();
        Some(Self {
            trackers,
            mappings,
            collections,
            tasks: super::tasks::parse(&root),
        })
    }

    /// The tasks the setup named, by tool and session.
    #[must_use]
    pub fn tasks(&self) -> &super::tasks::Tasks {
        &self.tasks
    }

    /// These findings with the tasks of `labels` for the sessions they do not name already, and for
    /// those whose tasks hold an activity the list does not ([`super::tasks::is_stale`]): the
    /// labeller asks about those again. What the setup labelled otherwise stays as it is.
    #[must_use]
    pub fn with_labels(mut self, labels: super::tasks::Tasks) -> Self {
        for (key, list) in labels {
            match self.tasks.entry(key) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(list);
                }
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    if super::tasks::is_stale(entry.get()) {
                        entry.insert(list);
                    }
                }
            }
        }
        self
    }

    /// These findings without the activity of the tasks that were forgotten: such a task stays, and
    /// counts as not classified.
    #[must_use]
    pub fn without_forgotten(mut self, forgotten: &super::forgotten::Forgotten) -> Self {
        for ((tool, session), list) in &mut self.tasks {
            for task in list.iter_mut() {
                if forgotten.has(tool, session, &task.activity) {
                    task.activity.clear();
                    task.unclear = false;
                }
            }
        }
        self
    }

    /// The `(tool, session)` of the sessions that have a task of this activity, by the letters in
    /// any case.
    #[must_use]
    pub fn sessions_of_activity(&self, activity: &str) -> Vec<(String, String)> {
        let wanted = activity.trim();
        self.tasks
            .iter()
            .filter(|(_, list)| {
                list.iter()
                    .any(|t| !t.activity.is_empty() && t.activity.eq_ignore_ascii_case(wanted))
            })
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// The mapping a folder (as [`assign::project_of`] gives it) is tied to. A named folder beats
    /// a repository name, and a longer name beats a shorter one.
    /// A folder inside a folder of a mapping belongs to that mapping: the folder itself is tried
    /// first, then each folder above it.
    fn mapping_of(&self, project: &str) -> Option<&Mapping> {
        let mut path = normalized(project);
        loop {
            if let Some(found) = self.mapping_at(&path) {
                return Some(found);
            }
            let parent = path.rsplit_once('/')?.0;
            if parent.is_empty() {
                return None;
            }
            path = parent.to_owned();
        }
    }

    /// The mapping a folder is tied to, without looking above it.
    fn mapping_at(&self, path: &str) -> Option<&Mapping> {
        let mut best: Option<(&Mapping, usize)> = None;
        for mapping in &self.mappings {
            for folder in &mapping.folders {
                let len = normalized(folder).len();
                if ends_with_parts(path, folder) && best.is_none_or(|(_, longest)| len > longest) {
                    best = Some((mapping, len));
                }
            }
        }
        if let Some((mapping, _)) = best {
            return Some(mapping);
        }
        let name = path.rsplit('/').next().filter(|n| !n.is_empty())?;
        self.mappings
            .iter()
            .find(|m| m.folders.is_empty() && repository_name(&m.repository) == name)
    }

    /// The address that opens a ticket in its tracker, for the ticket of a session of `project`
    /// (as the store keeps it): the tracker of the project's folder, when that tracker has a
    /// project with the key of the ticket, the setup found the tracker's address and its `kind` is
    /// one whose addresses are known (`YouTrack`, Jira, GitHub, GitLab). The name of the tracker
    /// decides only when it has no kind. `None` when any of that is missing: a link is never
    /// guessed.
    #[must_use]
    pub fn ticket_link(&self, project: &str, ticket: &str) -> Option<String> {
        // A ticket two trackers share a key for is shown as `WEB-4 (alpha)`: the id is the first word.
        let id = ticket.split_whitespace().next()?;
        let name = &self.mapping_of(project)?.tracker;
        if !self.accepts(Some(name), id) {
            return None;
        }
        let tracker = self
            .trackers
            .iter()
            .find(|t| t.name == *name && !t.url.is_empty())?;
        let url = &tracker.url;
        let kind = if tracker.kind.is_empty() {
            &tracker.name
        } else {
            &tracker.kind
        }
        .to_ascii_lowercase();
        let number = id
            .rsplit('-')
            .next()
            .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if kind.contains("youtrack") {
            Some(format!("{url}/issue/{id}"))
        } else if kind.contains("jira") {
            Some(format!("{url}/browse/{id}"))
        } else if kind.contains("github") {
            Some(format!("{url}/issues/{}", number?))
        } else if kind.contains("gitlab") {
            Some(format!("{url}/-/issues/{}", number?))
        } else {
            None
        }
    }

    /// `sessions` with the link of each ticket set (see [`Findings::ticket_link`]).
    pub fn link_tickets(&self, sessions: &mut [super::rules::SessionMinutes]) {
        for session in sessions {
            session.ticket_url = self
                .ticket_link(&session.project, &session.ticket)
                .unwrap_or_default();
        }
    }

    /// The trackers that have `prefix` as a project key.
    fn trackers_of_key(&self, prefix: &str) -> BTreeSet<&str> {
        self.mappings
            .iter()
            .filter(|m| m.project.eq_ignore_ascii_case(prefix))
            .map(|m| m.tracker.as_str())
            .collect()
    }

    /// Whether an id belongs to the tracker the session works with, or, when its folder is tied
    /// to none, to any tracker the findings know.
    fn accepts(&self, tracker: Option<&str>, id: &str) -> bool {
        let owners = self.trackers_of_key(id.split('-').next().unwrap_or_default());
        match tracker {
            Some(tracker) => owners.contains(tracker),
            None => !owners.is_empty(),
        }
    }

    /// Whether no tracker of the findings has a project with the key of the id.
    fn unclaimed(&self, id: &str) -> bool {
        self.trackers_of_key(id.split('-').next().unwrap_or_default())
            .is_empty()
    }

    /// What a report calls a ticket: the id, and the tracker after it when two trackers have a
    /// project with the key of the id. A saved filter names the ticket as the report shows it.
    fn qualified(&self, tracker: &str, id: &str) -> String {
        let prefix = id.split('-').next().unwrap_or_default();
        if tracker.is_empty() || self.trackers_of_key(prefix).len() < 2 {
            id.to_owned()
        } else {
            format!("{id} ({tracker})")
        }
    }

    /// What a report calls a project of a tracker: its key, and the tracker after it when two
    /// trackers have a project with that key, so the two are not one row.
    fn area_label(&self, tracker: &str, project: &str) -> String {
        if self.trackers_of_key(project).len() < 2 {
            project.to_owned()
        } else {
            format!("{project} ({tracker})")
        }
    }

    /// The project, the ticket, the tracker and the grouping of a session, from its working
    /// folder, its branch and how often its user named each id.
    #[must_use]
    pub fn assign(&self, folder: &str, branch: &str, named: &[(String, i64)]) -> Assigned {
        let project = assign::project_of(folder);
        if self.mappings.is_empty() {
            return Assigned {
                ticket: assign::ticket_for(folder, branch, named),
                collection: self.collection_of(&project, "", ""),
                project,
                ..Assigned::default()
            };
        }
        let mapping = self.mapping_of(&project);
        let tracker = mapping.map(|m| m.tracker.as_str());
        // The ids of the tracker first; then the ids no tracker has a project for, which the
        // findings say nothing about, so the plain rules take them as they are.
        let chain = |keep: &dyn Fn(&str) -> bool| {
            let from_name = |name: &str| {
                assign::tickets_in_name(name)
                    .into_iter()
                    .find(|id| keep(id))
            };
            assign::worktree_of(folder)
                .and_then(|name| from_name(&name))
                .or_else(|| {
                    assign::branch_names_work(branch)
                        .then(|| from_name(branch))
                        .flatten()
                })
                .or_else(|| {
                    let counts: Vec<(String, i64)> =
                        named.iter().filter(|(id, _)| keep(id)).cloned().collect();
                    assign::most_named(&counts)
                })
        };
        let ticket = chain(&|id| self.accepts(tracker, id))
            .or_else(|| chain(&|id| self.unclaimed(id)))
            .unwrap_or_default();
        let tracker = mapping.map(|m| m.tracker.clone()).unwrap_or_default();
        let key = mapping.map(|m| m.project.clone()).unwrap_or_default();
        let area = if key.is_empty() {
            String::new()
        } else {
            self.area_label(&tracker, &key)
        };
        let collection = self.collection_of(&project, &key, &area);
        let ticket = if ticket.is_empty() {
            ticket
        } else {
            self.qualified(&tracker, &ticket)
        };
        Assigned {
            project,
            ticket,
            area,
            collection,
        }
    }

    /// The first grouping that lists the key of the tracker project, its label (`WEB (alpha)`) or
    /// the last part of the folder. A grouping that lists the bare key takes every tracker's
    /// project with it; to tell clients that share a key apart it lists the label or the folders.
    fn collection_of(&self, project: &str, key: &str, label: &str) -> String {
        let last = normalized(project);
        let last = last.rsplit('/').next().unwrap_or_default();
        self.collections
            .iter()
            .find(|c| {
                c.projects.iter().any(|p| {
                    (!key.is_empty() && (p == key || p == label)) || (!last.is_empty() && p == last)
                })
            })
            .map(|c| c.name.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> Findings {
        Findings::try_parse(source).unwrap()
    }

    const TEXT: &str = r#"{
        "trackers": [{"name": "alpha"}, {"name": "beta"}],
        "mappings": [
            {"tracker": "alpha", "project": "PLAT", "repository": "git@h:t/shop.git", "folders": ["shop"]},
            {"tracker": "beta", "project": "BLOG", "repository": "git@h:t/blog.git", "folders": []},
            {"tracker": "", "project": "", "repository": "git@h:t/lab.git", "folders": ["lab"]}
        ],
        "groupings": [{"name": "work", "projects": ["PLAT", "BLOG"]}]
    }"#;

    #[test]
    fn a_label_fills_a_session_the_setup_left_out_and_replaces_a_dead_setup_label_only() {
        let found = parse(
            r#"{"tasks": [
                {"tool": "claude", "session": "live", "name": "Size the market", "activity": "Market analysis"},
                {"tool": "claude", "session": "dead", "name": "Plan it", "activity": "Planning"}
            ]}"#,
        );
        let labels = crate::activity::tasks::parse(&serde_json::json!({ "tasks": [
            {"tool": "claude", "session": "live", "name": "Other", "activity": "Development"},
            {"tool": "claude", "session": "dead", "name": "Plan the quarter", "activity": "Roadmap planning"},
            {"tool": "claude", "session": "new", "name": "Fix login", "activity": "Development"}
        ]}));
        let merged = found.with_labels(labels);
        let name = |session: &str| {
            merged.tasks()[&("claude".to_owned(), session.to_owned())][0]
                .name
                .clone()
        };
        assert_eq!(name("live"), "Size the market");
        assert_eq!(name("dead"), "Plan the quarter");
        assert_eq!(name("new"), "Fix login");
    }

    #[test]
    fn a_forgotten_activity_leaves_its_tasks_and_a_later_session_keeps_it() {
        use super::super::forgotten::Forgotten;
        let found = parse(
            r#"{"tasks": [
                {"tool": "claude", "session": "old", "name": "Size the market", "activity": "Market analysis"},
                {"tool": "claude", "session": "old", "name": "Fix login", "activity": "Development"},
                {"tool": "claude", "session": "new", "name": "Look at rivals", "activity": "Market analysis"}
            ]}"#,
        );
        let key = |session: &str| ("claude".to_owned(), session.to_owned());
        assert_eq!(
            found.sessions_of_activity("market ANALYSIS"),
            vec![key("new"), key("old")]
        );
        // Forgotten for the session that had it then; the later session is not in it.
        let mut forgotten = Forgotten::default();
        forgotten.add("Market analysis", [key("old")]);
        let after = found.without_forgotten(&forgotten);
        let old = &after.tasks()[&key("old")];
        assert_eq!(old[0].activity_key(), crate::activity::tasks::NO_ACTIVITY);
        assert_eq!(old[0].name, "Size the market");
        assert_eq!(old[1].activity, "Development");
        assert_eq!(after.tasks()[&key("new")][0].activity, "Market analysis");
        assert_eq!(
            after.sessions_of_activity("Market analysis"),
            vec![key("new")]
        );
    }

    #[test]
    fn a_mapping_without_a_project_and_a_file_that_is_not_json_say_nothing() {
        let found = parse(TEXT);
        assert_eq!(found.mappings.len(), 2);
        assert!(Findings::try_parse("not json").is_none());
        assert_eq!(
            parse(r#"{"mappings": "x", "groupings": [1]}"#),
            Findings::default()
        );
    }

    #[test]
    fn a_folder_matches_whole_parts_and_a_repository_name_is_the_fallback() {
        let found = parse(TEXT);
        assert_eq!(found.mapping_of("/w/shop").unwrap().project, "PLAT");
        assert_eq!(found.mapping_of("/w/team/shop").unwrap().project, "PLAT");
        assert!(found.mapping_of("/w/workshop").is_none());
        assert_eq!(found.mapping_of("/w/blog").unwrap().project, "BLOG");
        assert!(found.mapping_of("/w/lab").is_none());
        assert!(found.mapping_of("").is_none());
    }

    #[test]
    fn a_folder_inside_a_mapped_folder_belongs_to_its_mapping() {
        let found = parse(TEXT);
        assert_eq!(found.mapping_of("/w/shop/tasks").unwrap().project, "PLAT");
        assert_eq!(
            found.mapping_of("/w/team/shop/a/b").unwrap().project,
            "PLAT"
        );
        // By the repository name too, and a folder beside a mapped one is not inside it.
        assert_eq!(found.mapping_of("/w/blog/docs").unwrap().project, "BLOG");
        assert!(found.mapping_of("/w/workshop/tasks").is_none());
        assert_eq!(
            found.assign("/w/shop/tasks", "", &[]).area,
            found.assign("/w/shop", "", &[]).area
        );
    }

    #[test]
    fn the_longest_folder_name_wins() {
        let found = parse(
            r#"{"mappings": [
                {"tracker": "a", "project": "ONE", "folders": ["app"]},
                {"tracker": "b", "project": "TWO", "folders": ["client/app"]}
            ]}"#,
        );
        assert_eq!(found.mapping_of("/w/client/app").unwrap().project, "TWO");
        assert_eq!(found.mapping_of("/w/other/app").unwrap().project, "ONE");
    }

    #[test]
    fn two_trackers_with_one_key_are_told_apart_by_the_folder() {
        let found = parse(
            r#"{"mappings": [
                {"tracker": "alpha", "project": "WEB", "folders": ["a-site"]},
                {"tracker": "beta", "project": "WEB", "folders": ["b-site"]}
            ]}"#,
        );
        assert_eq!(
            found.assign("/w/a-site", "WEB-4", &[]).ticket,
            "WEB-4 (alpha)"
        );
        assert_eq!(
            found.assign("/w/b-site", "WEB-4", &[]).ticket,
            "WEB-4 (beta)"
        );
        // The projects are told apart too, so two organizations are two rows.
        assert_eq!(found.assign("/w/a-site", "", &[]).area, "WEB (alpha)");
        assert_eq!(found.assign("/w/b-site", "", &[]).area, "WEB (beta)");
    }

    #[test]
    fn a_tied_session_leaves_the_ids_of_another_tracker() {
        let found = parse(TEXT);
        // The shop is alpha's and its branch names only an id of beta's: no ticket.
        assert_eq!(found.assign("/w/shop", "BLOG-3-x", &[]).ticket, "");
        // The id of its own tracker, named once, beats another tracker's, named more often.
        let named = [("PLAT-12".to_owned(), 5), ("BLOG-3".to_owned(), 1)];
        assert_eq!(found.assign("/w/blog", "main", &named).ticket, "BLOG-3");
        // A key no tracker has is no claim, and the plain rules take the id.
        assert_eq!(found.assign("/w/shop", "ZZ-1-x", &[]).ticket, "ZZ-1");
        // A folder tied to none takes the id of any tracker.
        assert_eq!(found.assign("/w/other", "BLOG-3-x", &[]).ticket, "BLOG-3");
    }

    #[test]
    fn a_grouping_lists_a_key_for_every_tracker_or_a_label_for_one() {
        let found = parse(
            r#"{"mappings": [
                {"tracker": "alpha", "project": "WEB", "folders": ["site-a"]},
                {"tracker": "beta", "project": "WEB", "folders": ["site-b"]}
            ],
            "groupings": [
                {"name": "client a", "projects": ["WEB (alpha)"]},
                {"name": "everyone", "projects": ["WEB"]}
            ]}"#,
        );
        assert_eq!(found.assign("/w/site-a", "", &[]).collection, "client a");
        assert_eq!(found.assign("/w/site-b", "", &[]).collection, "everyone");
    }

    #[test]
    fn a_ticket_links_to_the_tracker_of_its_project_when_the_address_is_known() {
        let found = parse(
            r#"{"trackers": [
                {"name": "alpha", "kind": "YouTrack", "url": "https://track.example/"},
                {"name": "beta", "kind": "YouTrack"},
                {"name": "gamma", "kind": "Jira", "url": "https://jira.example"},
                {"name": "delta", "kind": "GitHub", "url": "https://github.com/o/r"},
                {"name": "eps", "kind": "GitLab", "url": "https://gitlab.example/o/r"},
                {"name": "zeta", "kind": "Other", "url": "https://other.example"},
                {"name": "eta", "kind": "YouTrack", "url": "javascript:alert(1)"}
            ],
            "mappings": [
                {"tracker": "alpha", "project": "PLAT", "folders": ["shop"]},
                {"tracker": "beta", "project": "BLOG", "folders": ["blog"]},
                {"tracker": "gamma", "project": "JI", "folders": ["jira"]},
                {"tracker": "delta", "project": "GH", "folders": ["gh"]},
                {"tracker": "eps", "project": "GL", "folders": ["gl"]},
                {"tracker": "zeta", "project": "OT", "folders": ["other"]},
                {"tracker": "eta", "project": "BAD", "folders": ["bad"]}
            ]}"#,
        );
        let link = |folder: &str, ticket: &str| found.ticket_link(folder, ticket);
        assert_eq!(
            link("/w/shop", "PLAT-12").as_deref(),
            Some("https://track.example/issue/PLAT-12")
        );
        assert_eq!(
            link("/w/shop", "PLAT-12 (alpha)").as_deref(),
            Some("https://track.example/issue/PLAT-12")
        );
        // No address, no tracker of the folder, no ticket, a kind with no known address, an
        // address that is not a web one: no link.
        assert_eq!(link("/w/blog", "BLOG-3"), None);
        assert_eq!(link("/w/elsewhere", "PLAT-12"), None);
        assert_eq!(link("/w/shop", ""), None);
        assert_eq!(link("/w/other", "OT-1"), None);
        assert_eq!(link("/w/bad", "BAD-1"), None);
        // A key the tracker has no project for is no ticket of it, even when the plain rules took it.
        assert_eq!(link("/w/shop", "ZZ-1"), None);
        assert_eq!(
            link("/w/jira", "JI-5").as_deref(),
            Some("https://jira.example/browse/JI-5")
        );
        assert_eq!(
            link("/w/gh", "GH-7").as_deref(),
            Some("https://github.com/o/r/issues/7")
        );
        assert_eq!(
            link("/w/gl", "GL-8").as_deref(),
            Some("https://gitlab.example/o/r/-/issues/8")
        );
    }

    #[test]
    fn the_kind_decides_the_form_and_the_address_is_made_clean() {
        let found = parse(
            r#"{"trackers": [
                {"name": "jira-board", "kind": "GitHub", "url": "https://github.com/o/r.git"},
                {"name": "dup", "kind": "YouTrack"},
                {"name": "dup", "kind": "YouTrack", "url": "https://t.example/base/?x=1#top"},
                {"name": "jira", "url": "https://j.example"},
                {"name": "secret", "kind": "GitLab", "url": "https://user:token@gitlab.example/o/r.git"},
                {"name": "ssh", "kind": "GitLab", "url": "git@gitlab.example:o/r.git"}
            ],
            "mappings": [
                {"tracker": "jira-board", "project": "GH", "folders": ["gh"]},
                {"tracker": "dup", "project": "DU", "folders": ["dup"]},
                {"tracker": "jira", "project": "JI", "folders": ["ji"]},
                {"tracker": "secret", "project": "SE", "folders": ["se"]},
                {"tracker": "ssh", "project": "SS", "folders": ["ss"]}
            ]}"#,
        );
        let link = |folder: &str, ticket: &str| found.ticket_link(folder, ticket);
        // The kind wins over a name that says another tracker; a `.git` is dropped.
        assert_eq!(
            link("/w/gh", "GH-7").as_deref(),
            Some("https://github.com/o/r/issues/7")
        );
        // The entry that has an address is used, without its query and fragment.
        assert_eq!(
            link("/w/dup", "DU-1").as_deref(),
            Some("https://t.example/base/issue/DU-1")
        );
        // With no kind the name decides.
        assert_eq!(
            link("/w/ji", "JI-2").as_deref(),
            Some("https://j.example/browse/JI-2")
        );
        // An address with a credential, or one that is not a web address, is not kept.
        assert_eq!(link("/w/se", "SE-3"), None);
        assert_eq!(link("/w/ss", "SS-4"), None);
    }

    #[test]
    fn sessions_get_the_link_of_their_ticket() {
        let found = parse(
            r#"{"trackers": [
                {"name": "alpha", "kind": "YouTrack", "url": "https://track.example"},
                {"name": "beta", "kind": "YouTrack"}
            ],
            "mappings": [
                {"tracker": "alpha", "project": "PLAT", "folders": ["shop"]},
                {"tracker": "beta", "project": "BLOG", "folders": ["blog"]}
            ]}"#,
        );
        let session = |project: &str, ticket: &str| super::super::rules::SessionMinutes {
            tool: "claude".to_owned(),
            session: ticket.to_owned(),
            project: project.to_owned(),
            ticket: ticket.to_owned(),
            ticket_url: "stale".to_owned(),
            area: String::new(),
            collection: String::new(),
            tasks: Vec::new(),
            unattended: false,
            minutes: Vec::new(),
        };
        let mut sessions = vec![
            session("/w/shop", "PLAT-12"),
            session("/w/blog", "BLOG-3"),
            session("/w/shop", ""),
        ];
        found.link_tickets(&mut sessions);
        let urls: Vec<&str> = sessions.iter().map(|s| s.ticket_url.as_str()).collect();
        assert_eq!(urls, ["https://track.example/issue/PLAT-12", "", ""]);
    }

    #[test]
    fn a_half_written_file_is_not_findings() {
        assert!(Findings::try_parse("{\"mappings\": [").is_none());
        assert!(Findings::try_parse("[]").is_none());
        assert!(Findings::try_parse("{}").is_some());
    }
}
