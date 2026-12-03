//! Assigning sessions by the findings of the setup: fixture sessions in three repositories of two
//! trackers. The first part asks the rules directly; the second runs the store against the
//! embedded PostgreSQL and is ignored by default: `cargo test -- --ignored`.

#![cfg(unix)]
// Test code: a failed `unwrap` is a failed test.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

mod common;

use common::sessions::{at, run, session};
use construct_agent::activity::assign;
use construct_agent::activity::findings::{Assigned, Findings, NO_GROUP};
use construct_agent::activity::rules::{
    Day, Grouping, Kind, PARTS_PER_MINUTE, SessionMinutes, calculate,
};
use construct_agent::dashboard::Filter;
use construct_agent::dashboard::default_activity;
use construct_agent::dashboard_numbers::{Spec, numbers, respond};
use serde_json::{Value, json};

/// Two trackers, in different organizations, and three repositories: the shop and the blog are
/// tied to a project each, the lab to none. The shop and the blog make the group `work`.
const FINDINGS: &str = r#"{
    "trackers": [
        { "name": "alpha", "kind": "issue tracker", "evidence": "PLAT-12 in the history" },
        { "name": "beta", "kind": "issue tracker", "evidence": "BLOG-3 in the history" }
    ],
    "mappings": [
        { "tracker": "alpha", "project": "PLAT", "repository": "git@git.example.test:team/shop.git",
          "folders": ["shop"], "important": true },
        { "tracker": "beta", "project": "BLOG", "repository": "git@git.example.test:team/blog.git",
          "folders": ["blog"], "important": true },
        { "tracker": "", "project": "", "repository": "git@git.example.test:team/lab.git",
          "folders": ["lab"], "important": false }
    ],
    "groupings": [{ "name": "work", "projects": ["PLAT", "BLOG"] }]
}"#;

fn parse(source: &str) -> Findings {
    Findings::try_parse(source).unwrap()
}

/// What a session is: its folder, its branch and the ids its user named.
struct Place {
    name: &'static str,
    folder: &'static str,
    branch: &'static str,
    named: &'static [(&'static str, i64)],
}

fn places() -> Vec<Place> {
    vec![
        // The branch names a ticket of the other tracker; the folder says which tracker counts.
        Place {
            name: "shop",
            folder: "/w/shop",
            branch: "feature/BLOG-3-copy",
            named: &[("PLAT-12", 2)],
        },
        Place {
            name: "shop-worktree",
            folder: "/w/shop/.claude/worktrees/PLAT-20-cart",
            branch: "main",
            named: &[],
        },
        Place {
            name: "blog",
            folder: "/w/blog",
            branch: "BLOG-3-post",
            named: &[("PLAT-12", 5)],
        },
        Place {
            name: "lab",
            folder: "/w/lab",
            branch: "LAB-1-try",
            named: &[],
        },
    ]
}

/// The session the time rules take, as the findings assigned it: ten minutes from `start`.
fn in_report(name: &str, assigned: &Assigned, start: i64) -> SessionMinutes {
    let mut built = session(
        "claude",
        name,
        &assigned.project,
        &assigned.ticket,
        &run(start, 10),
    );
    built.area.clone_from(&assigned.area);
    built.collection.clone_from(&assigned.collection);
    built
}

/// The fixture sessions as the findings assign them, ten minutes each, an hour apart.
fn assigned_sessions(found: &Findings) -> Vec<SessionMinutes> {
    places()
        .iter()
        .zip(0..)
        .map(|(p, i)| {
            let assigned = found.assign(p.folder, p.branch, &named(p));
            in_report(p.name, &assigned, at("2026-11-10T08:00") + i * 60)
        })
        .collect()
}

fn one_day() -> Day {
    Day {
        label: "2026-11-10".into(),
        start: at("2026-11-10T00:00"),
        end: at("2026-11-11T00:00"),
    }
}

fn named(place: &Place) -> Vec<(String, i64)> {
    place
        .named
        .iter()
        .map(|(id, n)| ((*id).to_owned(), *n))
        .collect()
}

fn assign_all(findings: &Findings) -> BTreeMap<&'static str, Assigned> {
    places()
        .iter()
        .map(|p| (p.name, findings.assign(p.folder, p.branch, &named(p))))
        .collect()
}

#[test]
fn each_session_lands_on_the_ticket_of_its_own_tracker() {
    let got = assign_all(&parse(FINDINGS));
    // The shop is alpha's: the id of the blog's tracker in its branch is left, the id its user
    // names is taken.
    assert_eq!(got["shop"].ticket, "PLAT-12");
    assert_eq!(got["shop-worktree"].ticket, "PLAT-20");
    assert_eq!(got["shop-worktree"].project, "/w/shop");
    // The blog is beta's: its branch gives the ticket, and the id of alpha's that its user names
    // more often does not take its place.
    assert_eq!(got["blog"].ticket, "BLOG-3");
}

#[test]
fn a_folder_tied_to_a_project_is_grouped_under_it() {
    let got = assign_all(&parse(FINDINGS));
    assert_eq!(got["shop"].area, "PLAT");
    assert_eq!(got["shop-worktree"].area, "PLAT");
    assert_eq!(got["blog"].area, "BLOG");
    assert_eq!(got["shop"].collection, "work");
    assert_eq!(got["blog"].collection, "work");

    // Both shop folders are one group in a report by project, the lab keeps its own name.
    let sessions = assigned_sessions(&parse(FINDINGS));
    let day = one_day();
    let keys = |grouping| -> Vec<(String, u64)> {
        let report =
            calculate(&sessions, std::slice::from_ref(&day), Kind::Both, grouping).unwrap();
        let mut groups: Vec<_> = report
            .groups
            .into_iter()
            .map(|g| (g.key, g.parts))
            .collect();
        groups.sort();
        groups
    };
    let ten = 10 * PARTS_PER_MINUTE;
    assert_eq!(
        keys(Grouping::Project),
        [
            ("BLOG".to_owned(), ten),
            ("PLAT".to_owned(), 2 * ten),
            ("lab".to_owned(), ten)
        ]
    );
    assert_eq!(
        keys(Grouping::Collection),
        [(NO_GROUP.to_owned(), ten), ("work".to_owned(), 3 * ten)]
    );
}

#[test]
fn with_no_findings_the_plain_rules_decide() {
    let none = Findings::default();
    for place in places() {
        let got = none.assign(place.folder, place.branch, &named(&place));
        assert_eq!(
            got.project,
            assign::project_of(place.folder),
            "{}",
            place.name
        );
        assert_eq!(
            got.ticket,
            assign::ticket_for(place.folder, place.branch, &named(&place)),
            "{}",
            place.name
        );
        assert_eq!((got.area.as_str(), got.collection.as_str()), ("", ""));
    }
    // A file that says nothing assigns as no file does.
    assert_eq!(assign_all(&parse("{}")), assign_all(&none));
    // The lab is tied to no project, so the findings leave it to the plain rules.
    let with = assign_all(&parse(FINDINGS));
    assert_eq!(with["lab"], assign_all(&none)["lab"]);
    assert_eq!(with["lab"].ticket, "LAB-1");
}

#[test]
fn a_name_the_user_gave_still_holds_when_the_findings_name_the_project() {
    let found = parse(FINDINGS);
    let a = found.assign("/w/shop", "main", &[]);
    let session = in_report("s", &a, at("2026-11-10T08:00"));
    let day = one_day();
    let ask = |hidden: &[&str], names: &[(&str, &str)]| {
        numbers(
            std::slice::from_ref(&session),
            std::slice::from_ref(&day),
            &Spec {
                kind: Some(Kind::Person),
                grouping: Some(Grouping::Project),
                filter: Filter::default(),
                hidden_projects: hidden.iter().map(|s| (*s).to_owned()).collect(),
                project_names: names
                    .iter()
                    .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
                    .collect(),
                ..Spec::default()
            },
        )
        .unwrap()
    };
    // Without a correction the page names the project by the findings.
    assert_eq!(ask(&[], &[]).groups[0].key, "PLAT");
    // A rename made by the folder, by the old name or by the new one wins over the findings.
    for key in ["/w/shop", "shop", "PLAT"] {
        assert_eq!(ask(&[], &[(key, "Store")]).groups[0].key, "Store", "{key}");
    }
    // So does hiding, whichever way the project was named.
    for key in ["/w/shop", "shop", "PLAT"] {
        let answer = ask(&[key], &[]);
        assert!(answer.groups.is_empty(), "{key}");
        assert_eq!(answer.hidden_projects, 1, "{key}");
    }
}

#[test]
fn two_trackers_with_one_project_key_are_two_rows_in_a_report() {
    let found = parse(
        r#"{"mappings": [
            {"tracker": "alpha", "project": "WEB", "folders": ["site-a"]},
            {"tracker": "beta", "project": "WEB", "folders": ["site-b"]}
        ]}"#,
    );
    let sessions: Vec<SessionMinutes> = [("a", "/w/site-a"), ("b", "/w/site-b")]
        .iter()
        .zip(0..)
        .map(|((name, folder), i)| {
            let assigned = found.assign(folder, "WEB-4", &[]);
            in_report(name, &assigned, at("2026-11-10T08:00") + i * 60)
        })
        .collect();
    let day = one_day();
    let report = calculate(&sessions, &[day], Kind::Both, Grouping::Project).unwrap();
    let mut keys: Vec<_> = report.groups.iter().map(|g| g.key.as_str()).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["WEB (alpha)", "WEB (beta)"]);
}

#[test]
fn two_folders_tied_to_one_project_are_one_group_and_the_groupings_only_case_groups() {
    let found = parse(
        r#"{"mappings": [
            {"tracker": "alpha", "project": "PLAT", "folders": ["shop", "shop-old"]}
        ],
        "groupings": [{"name": "one", "projects": ["PLAT"]}, {"name": "two", "projects": ["PLAT"]}]}"#,
    );
    let sessions: Vec<SessionMinutes> = [("a", "/w/shop"), ("b", "/w/shop-old")]
        .iter()
        .zip(0..)
        .map(|((name, folder), i)| {
            in_report(
                name,
                &found.assign(folder, "main", &[]),
                at("2026-11-10T08:00") + i * 60,
            )
        })
        .collect();
    assert_ne!(sessions[0].project, sessions[1].project);
    let day = one_day();
    let by = |grouping| {
        let report = calculate(&sessions, std::slice::from_ref(&day), Kind::Both, grouping);
        let report = report.unwrap();
        (report.groups.len(), report.groups[0].key.clone())
    };
    assert_eq!(by(Grouping::Project), (1, "PLAT".to_owned()));
    // The first grouping that lists the project wins.
    assert_eq!(by(Grouping::Collection), (1, "one".to_owned()));

    // Groupings with no mapping group by the name of the folder.
    let only = parse(r#"{"groupings": [{"name": "clients", "projects": ["lab"]}]}"#);
    assert_eq!(only.assign("/w/lab", "", &[]).collection, "clients");
}

#[test]
fn a_widget_that_groups_by_collection_is_answered_through_the_page_request() {
    let sessions = assigned_sessions(&parse(FINDINGS));
    let mut document = default_activity();
    document["payload"]["widgets"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": "by-project", "kind": "table", "group_by": "collection",
            "position": { "column": 0, "row": 13, "width": 6, "height": 5 }
        }));
    let id = "by-project";
    let request = json!({
        "widget": id,
        "days": [{ "label": "2026-11-10", "start": "2026-11-10T00:00:00Z", "end": "2026-11-11T00:00:00Z" }],
    })
    .to_string();
    let reply: Value =
        serde_json::from_str(&respond(
            &request,
            Some(&document),
            |_| Ok(sessions.clone()),
        ))
        .unwrap();
    let keys: Vec<&str> = reply["groups"]
        .as_array()
        .unwrap_or_else(|| panic!("no groups in {reply}"))
        .iter()
        .map(|g| g["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["work", NO_GROUP]);
}

#[cfg(target_os = "linux")]
mod store {
    use super::*;
    use connectors::{Author, Record, Role, Turn};
    use construct_agent::activity::{RULES_VERSION, Session};
    use construct_agent::records::{FileSink, Sink};

    use crate::common::pg_stand::PgStand as Stand;

    /// One user message at `minute` past 08:00 of the day, from `place`.
    fn said(place: &Place, minute: i64) -> Record {
        Record::Turn(Turn {
            tool: "claude".into(),
            session: place.name.into(),
            time: format!("2026-11-10T08:{minute:02}:00Z"),
            folder: place.folder.into(),
            branch: place.branch.into(),
            role: Role::User,
            author: Author::Person,
            text: place
                .named
                .iter()
                .map(|(id, _)| format!("about {id}"))
                .collect::<Vec<_>>()
                .join(" "),
            tools: Vec::new(),
        })
    }

    fn sink(stand: &Stand) -> FileSink {
        let mut sink = FileSink::new(&stand.root.join("records-dir"));
        for (i, place) in places().iter().enumerate() {
            for minute in 0..3 {
                sink.append(&said(place, i64::try_from(i).unwrap() * 10 + minute))
                    .unwrap();
            }
        }
        sink
    }

    type Done = Box<dyn Fn(&BTreeMap<String, Session>) -> bool>;

    fn by_name(sessions: &[Session]) -> BTreeMap<String, Session> {
        sessions
            .iter()
            .map(|s| (s.session.clone(), s.clone()))
            .collect()
    }

    async fn reports(store: &construct_agent::activity::Store) -> Vec<Vec<(String, u64)>> {
        let day = Day {
            label: "2026-11-10".into(),
            start: at("2026-11-10T00:00"),
            end: at("2026-11-11T00:00"),
        };
        let mut all = Vec::new();
        for grouping in [Grouping::Project, Grouping::Ticket, Grouping::Tool] {
            let report = store
                .activity(std::slice::from_ref(&day), Kind::Both, grouping)
                .await
                .unwrap();
            all.push(
                report
                    .groups
                    .into_iter()
                    .map(|g| (g.key, g.parts))
                    .collect(),
            );
        }
        all
    }

    #[tokio::test]
    #[ignore = "starts PostgreSQL; run with --ignored"]
    async fn the_store_assigns_by_the_findings_and_with_none_gives_the_plain_numbers() {
        let stand = Stand::new("act-findings").await;
        let store = stand.store().await;
        let sink = sink(&stand);
        store.rebuild(&sink).await.unwrap();
        let plain = reports(&store).await;
        let plain_sessions = store.sessions().await.unwrap();

        // The findings tell the sessions apart: the shop gets its own tracker's ticket.
        let changed = store.set_findings(parse(FINDINGS)).await.unwrap();
        assert_eq!(
            changed,
            [
                ("claude".to_owned(), "blog".to_owned()),
                ("claude".to_owned(), "shop".to_owned()),
                ("claude".to_owned(), "shop-worktree".to_owned())
            ]
        );
        let found = by_name(&store.sessions().await.unwrap());
        assert_eq!(found["shop"].ticket, "PLAT-12");
        assert_eq!(found["blog"].ticket, "BLOG-3");
        assert_eq!(found["shop-worktree"].area, "PLAT");
        assert_eq!(found["lab"].area, "");

        // A rebuild from the files under the same findings gives the same sessions.
        let with_findings = store.sessions().await.unwrap();
        store.rebuild(&sink).await.unwrap();
        assert_eq!(store.sessions().await.unwrap(), with_findings);

        // The same findings again change nothing; none at all give back the plain numbers.
        assert!(
            store
                .set_findings(parse(FINDINGS))
                .await
                .unwrap()
                .is_empty()
        );
        let undone = store.set_findings(Findings::default()).await.unwrap();
        assert_eq!(undone.len(), 3);
        assert_eq!(store.sessions().await.unwrap(), plain_sessions);
        assert_eq!(reports(&store).await, plain);
        store.close().await;
        stand.finish().await;
    }

    #[tokio::test]
    #[ignore = "starts PostgreSQL; run with --ignored"]
    async fn the_tasks_of_the_findings_are_joined_to_the_sessions_and_go_with_them() {
        let stand = Stand::new("act-findings-tasks").await;
        let store = stand.store().await;
        store.rebuild(&sink(&stand)).await.unwrap();
        let named = |minutes: &[construct_agent::activity::rules::SessionMinutes]| {
            minutes
                .iter()
                .map(|s| {
                    (
                        s.session.clone(),
                        s.tasks.first().cloned().unwrap_or_default(),
                    )
                })
                .collect::<BTreeMap<_, _>>()
        };
        assert!(
            named(&store.session_minutes().await.unwrap())
                .values()
                .all(|task| task.activity.is_empty())
        );

        let labels = json!({ "tasks": [{ "tool": "claude", "session": "shop",
            "name": "Size the market", "product": "Atlas", "activity": "market analysis" }] });
        store
            .set_findings(Findings::try_parse(&labels.to_string()).unwrap())
            .await
            .unwrap();
        let found = named(&store.session_minutes().await.unwrap());
        assert_eq!(found["shop"].activity, "Market analysis");
        assert_eq!(found["shop"].product, "Atlas");
        assert_eq!(found["blog"].activity, "");

        store.set_findings(Findings::default()).await.unwrap();
        assert!(
            named(&store.session_minutes().await.unwrap())
                .values()
                .all(|task| task.activity.is_empty())
        );
        store.close().await;
        stand.finish().await;
    }

    #[tokio::test]
    #[ignore = "starts PostgreSQL; run with --ignored"]
    async fn a_session_gets_the_link_of_its_ticket_from_the_url_of_its_tracker() {
        let stand = Stand::new("act-findings-links").await;
        let store = stand.store().await;
        store.rebuild(&sink(&stand)).await.unwrap();
        let linked = FINDINGS.replace(
            r#"{ "name": "alpha", "kind": "issue tracker", "evidence": "PLAT-12 in the history" }"#,
            r#"{ "name": "alpha", "kind": "YouTrack", "url": "https://track.example" }"#,
        );
        assert_ne!(linked, FINDINGS);
        store.set_findings(parse(&linked)).await.unwrap();
        let urls = |minutes: &[construct_agent::activity::rules::SessionMinutes]| {
            minutes
                .iter()
                .map(|s| (s.session.clone(), s.ticket_url.clone()))
                .collect::<BTreeMap<_, _>>()
        };
        let found = urls(&store.session_minutes().await.unwrap());
        // The shop's tracker has an address; the blog's has none.
        assert_eq!(found["shop"], "https://track.example/issue/PLAT-12");
        assert_eq!(found["blog"], "");
        store.close().await;
        stand.finish().await;
    }

    #[tokio::test]
    #[ignore = "starts PostgreSQL; run with --ignored"]
    async fn a_changed_mapping_assigns_again_only_the_sessions_it_touches() {
        let stand = Stand::new("act-findings-touch").await;
        let store = stand.store().await;
        store.rebuild(&sink(&stand)).await.unwrap();
        store.set_findings(parse(FINDINGS)).await.unwrap();
        let before = by_name(&store.sessions().await.unwrap());

        // The lab now belongs to the blog's project.
        let moved = FINDINGS.replace(
            r#""tracker": "", "project": "", "repository": "git@git.example.test:team/lab.git""#,
            r#""tracker": "beta", "project": "BLOG", "repository": "git@git.example.test:team/lab.git""#,
        );
        assert_ne!(moved, FINDINGS);
        let changed = store.set_findings(parse(&moved)).await.unwrap();
        assert_eq!(changed, [("claude".to_owned(), "lab".to_owned())]);
        let after = by_name(&store.sessions().await.unwrap());
        assert_eq!(after["lab"].area, "BLOG");
        assert_eq!(after["lab"].collection, "work");
        for name in ["shop", "shop-worktree", "blog"] {
            assert_eq!(after[name], before[name], "{name}");
        }
        store.close().await;
        stand.finish().await;
    }

    #[tokio::test]
    #[ignore = "starts PostgreSQL; run with --ignored"]
    async fn a_store_of_the_older_rules_is_made_again() {
        let stand = Stand::new("act-findings-version").await;
        let store = stand.store().await;
        store.rebuild(&sink(&stand)).await.unwrap();
        store.close().await;

        // The store as the older rules made it: no columns for the findings.
        let mut conn = stand.connect().await;
        for statement in [
            "update activity.rules set version = 2",
            "alter table activity.sessions drop column area",
            "alter table activity.sessions drop column collection",
        ] {
            sqlx::query(statement).execute(&mut conn).await.unwrap();
        }
        drop(conn);

        let store = stand.store().await;
        let version: i32 = sqlx::query_scalar("select version from activity.rules")
            .fetch_one(&mut stand.connect().await)
            .await
            .unwrap();
        assert_eq!(version, RULES_VERSION);
        const { assert!(RULES_VERSION > 2) };
        assert!(store.sessions().await.unwrap().is_empty());
        store.rebuild(&sink(&stand)).await.unwrap();
        assert_eq!(store.sessions().await.unwrap().len(), 4);
        store.close().await;
        stand.finish().await;
    }

    /// The tasks the store has joined to the sessions: the name of the first task of each.
    async fn task_names(store: &construct_agent::activity::Store) -> BTreeMap<String, String> {
        store
            .session_minutes()
            .await
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s.session.clone(),
                    s.tasks.first().map(|t| t.name.clone()).unwrap_or_default(),
                )
            })
            .collect()
    }

    async fn wait_for_names(
        store: &construct_agent::activity::Store,
        what: &str,
        done: impl Fn(&BTreeMap<String, String>) -> bool,
    ) {
        let start = std::time::Instant::now();
        while !done(&task_names(store).await) {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(30),
                "{what}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }

    /// The feed reads `labels.json` next to `findings.json`: at the start and when it changes. A
    /// label of the setup is kept when the file has one for the same session.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "starts PostgreSQL; run with --ignored"]
    async fn the_feed_adds_the_labels_the_agent_made_and_keeps_the_setups() {
        use construct_agent::activity::Feed;
        use construct_agent::workspace::Workspace;
        use std::sync::Arc;

        let stand = Stand::new("act-labels-feed").await;
        let store = Arc::new(stand.store().await);
        let workspace = Arc::new(Workspace::open(&stand.root.join("data")).unwrap());
        workspace
            .write(
                "findings.json",
                r#"{"tasks":[{"tool":"claude","session":"shop","name":"The setup's name","activity":"Roadmap planning"}]}"#,
            )
            .unwrap();
        workspace
            .write(
                "labels.json",
                r#"{"tasks":[
                    {"tool":"claude","session":"shop","name":"The agent's name","activity":"Development"},
                    {"tool":"claude","session":"blog","name":"Compare the rivals","activity":"Market analysis"}],
                  "sessions":[]}"#,
            )
            .unwrap();
        let feed = Feed::new();
        feed.watch_findings(Arc::clone(&workspace));
        let files = sink(&stand);
        let task = {
            let (feed, store) = (feed.clone(), Arc::clone(&store));
            tokio::spawn(async move { feed.run(&store, &files).await })
        };
        wait_for_names(&store, "the labels were not read at the start", |n| {
            n.get("blog").is_some_and(|n| n == "Compare the rivals")
        })
        .await;
        assert_eq!(task_names(&store).await["shop"], "The setup's name");

        // A change of the labels alone is read, with the findings as they were.
        workspace
            .write(
                "labels.json",
                r#"{"tasks":[{"tool":"claude","session":"lab","name":"Size the market","activity":"Market analysis"}],"sessions":[]}"#,
            )
            .unwrap();
        feed.findings_changed();
        wait_for_names(&store, "the changed labels were not read", |n| {
            n.get("lab").is_some_and(|n| n == "Size the market")
                && n.get("blog").is_some_and(String::is_empty)
        })
        .await;
        task.abort();
        let _ = task.await;
        store.close().await;
        stand.finish().await;
    }

    /// The activity of the first task of each session, as a report groups by it.
    async fn task_activities(store: &construct_agent::activity::Store) -> BTreeMap<String, String> {
        store
            .session_minutes()
            .await
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s.session.clone(),
                    s.tasks
                        .first()
                        .map(|t| t.activity_key().to_owned())
                        .unwrap_or_default(),
                )
            })
            .collect()
    }

    /// The labels of the forget tests: a task of Development and a task of Market analysis.
    const FORGET_LABELS: &str = r#"{"tasks":[
        {"tool":"claude","session":"shop","name":"Fix login","activity":"Development"},
        {"tool":"claude","session":"blog","name":"Compare the rivals","activity":"Market analysis"}],
      "sessions":[]}"#;

    /// What a forget test works with: the stand, the store, the workspace, the feed and its task.
    struct ForgetFeed {
        stand: Stand,
        store: std::sync::Arc<construct_agent::activity::Store>,
        workspace: std::sync::Arc<construct_agent::workspace::Workspace>,
        feed: construct_agent::activity::Feed,
        task: tokio::task::JoinHandle<()>,
    }

    impl ForgetFeed {
        /// Runs a feed over `FORGET_LABELS` and waits until it has read them.
        async fn start(name: &str) -> Self {
            use construct_agent::activity::Feed;
            use construct_agent::workspace::Workspace;
            use std::sync::Arc;

            let stand = Stand::new(name).await;
            let store = Arc::new(stand.store().await);
            let workspace = Arc::new(Workspace::open(&stand.root.join("data")).unwrap());
            workspace.write("labels.json", FORGET_LABELS).unwrap();
            let feed = Feed::new();
            feed.watch_findings(Arc::clone(&workspace));
            let files = sink(&stand);
            let task = {
                let (feed, store) = (feed.clone(), Arc::clone(&store));
                tokio::spawn(async move { feed.run(&store, &files).await })
            };
            let started = Self {
                stand,
                store,
                workspace,
                feed,
                task,
            };
            started
                .wait("the labels were not read", |a| {
                    a.get("blog").is_some_and(|a| a == "Market analysis")
                })
                .await;
            started
        }

        /// Waits until the activities of the sessions are as `done` says.
        async fn wait(&self, what: &str, done: impl Fn(&BTreeMap<String, String>) -> bool) {
            let start = std::time::Instant::now();
            while !done(&task_activities(&self.store).await) {
                assert!(
                    start.elapsed() < std::time::Duration::from_secs(30),
                    "{what}"
                );
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }

        /// The minutes of all sessions together.
        async fn minutes(&self) -> usize {
            self.store
                .session_minutes()
                .await
                .unwrap()
                .iter()
                .map(|s| s.minutes.len())
                .sum()
        }

        /// Forgets the activity once the feed is ready for it; answers how many sessions had it.
        async fn forget(&self, activity: &str) -> usize {
            let start = std::time::Instant::now();
            loop {
                match self.feed.forget_activity(activity) {
                    Ok(count) => return count,
                    Err(why) => {
                        assert!(
                            start.elapsed() < std::time::Duration::from_secs(30),
                            "{why}"
                        );
                        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    }
                }
            }
        }

        async fn finish(self) {
            self.task.abort();
            let _ = self.task.await;
            self.store.close().await;
            self.stand.finish().await;
        }
    }

    /// Forgetting an activity through the feed: the sessions that had it count as not classified
    /// with their time, the file keeps them across a read of the labels, and a session labelled
    /// with the activity later counts under it again.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "starts PostgreSQL; run with --ignored"]
    async fn a_forgotten_activity_counts_as_not_classified_until_a_later_session_has_it() {
        let forget = ForgetFeed::start("act-forget-feed").await;
        let minutes = forget.minutes().await;

        assert_eq!(forget.forget("market analysis").await, 1);
        forget
            .wait("the forgotten activity stayed", |a| {
                a.get("blog").is_some_and(|a| a == "Not classified")
            })
            .await;
        assert_eq!(task_activities(&forget.store).await["shop"], "Development");
        // The time stays, and "Not classified" cannot be forgotten.
        assert_eq!(forget.minutes().await, minutes);
        assert!(forget.feed.forget_activity("Not classified").is_err());

        // A new read of the labels does not bring it back; a later session with it counts.
        forget
            .workspace
            .write(
                "labels.json",
                r#"{"tasks":[
                    {"tool":"claude","session":"shop","name":"Fix login","activity":"Development"},
                    {"tool":"claude","session":"blog","name":"Compare the rivals","activity":"Market analysis"},
                    {"tool":"claude","session":"lab","name":"Size the market","activity":"Market analysis"}],
                  "sessions":[]}"#,
            )
            .unwrap();
        forget.feed.findings_changed();
        forget
            .wait("a later session was not counted under the activity", |a| {
                a.get("lab").is_some_and(|a| a == "Market analysis")
            })
            .await;
        assert_eq!(
            task_activities(&forget.store).await["blog"],
            "Not classified"
        );
        forget.finish().await;
    }

    /// A forgotten list that cannot be read keeps the last good state, and the next forget
    /// refuses to write over it.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "starts PostgreSQL; run with --ignored"]
    async fn a_damaged_forgotten_list_keeps_the_last_good_state_and_is_not_written_over() {
        let forget = ForgetFeed::start("act-forget-damaged").await;
        assert_eq!(forget.forget("Market analysis").await, 1);
        forget
            .wait("the forgotten activity stayed", |a| {
                a.get("blog").is_some_and(|a| a == "Not classified")
            })
            .await;

        let reads = forget.feed.findings_reads();
        forget
            .workspace
            .write("forgotten.json", "not json")
            .unwrap();
        forget.feed.findings_changed();
        // The feed has looked at the damaged file, and has not taken it for an empty one.
        let start = std::time::Instant::now();
        while forget.feed.findings_reads() == reads {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(30),
                "no look"
            );
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        assert!(forget.feed.forget_activity("Development").is_err());
        assert_eq!(
            forget.workspace.read_whole("forgotten.json", 1024).unwrap(),
            "not json"
        );
        assert_eq!(
            task_activities(&forget.store).await["blog"],
            "Not classified"
        );
        forget.finish().await;
    }

    /// Two sessions of a person, "rivals" and "plan", in the records under `data`.
    fn write_two_sessions(data: &std::path::Path) {
        let mut files = FileSink::new(data);
        for (session, minute, text) in [
            ("rivals", 0, "look at the competitors of Atlas"),
            ("plan", 30, "prepare the weekly review"),
        ] {
            for extra in 0..3 {
                files
                    .append(&Record::Turn(Turn {
                        tool: "claude-code".into(),
                        session: session.into(),
                        time: format!("2026-11-10T09:{:02}:00Z", minute + extra),
                        folder: "/w/atlas".into(),
                        branch: String::new(),
                        role: Role::User,
                        author: Author::Person,
                        text: text.into(),
                        tools: Vec::new(),
                    }))
                    .unwrap();
            }
            files.flush_session("claude-code", session).unwrap();
        }
    }

    /// The whole path: the labeller asks a model about two sessions of the records, writes the
    /// labels, the feed applies them, and the store's report by activity and by task shows them.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "starts PostgreSQL; run with --ignored"]
    async fn two_sessions_the_agent_labelled_show_their_names_and_activities_in_the_numbers() {
        use async_trait::async_trait;
        use construct_agent::activity::Feed;
        use construct_agent::activity::label::{Answer, Ask, Labeller};
        use construct_agent::settings::{Settings, Update};
        use construct_agent::workspace::Workspace;
        use std::sync::Arc;

        struct Model;
        #[async_trait]
        impl Ask for Model {
            async fn ask(&self, _: &str, user: &str) -> Answer {
                Answer::Text(
                    if user.contains("competitors") {
                        r#"[{"name":"Compare the rivals","activity":"Market analysis"}]"#
                    } else {
                        r#"[{"name":"Plan the weekly review","activity":"Roadmap planning"}]"#
                    }
                    .to_owned(),
                )
            }
        }

        let stand = Stand::new("act-labels-whole").await;
        let store = Arc::new(stand.store().await);
        let data = stand.root.join("data");
        write_two_sessions(&data);
        let workspace = Arc::new(Workspace::open(&data).unwrap());
        let feed = Feed::new();
        feed.watch_findings(Arc::clone(&workspace));
        let task = {
            let (feed, store) = (feed.clone(), Arc::clone(&store));
            tokio::spawn(async move { feed.run(&store, &FileSink::new(&data)).await })
        };
        wait_for_names(&store, "the sessions were not built", |n| n.len() == 2).await;
        assert!(task_names(&store).await.values().all(String::is_empty));

        let settings = Settings::open(&stand.root.join("config")).unwrap();
        settings
            .apply(Update::parse(r#"{"collection":{"enabled":true}}"#).unwrap())
            .unwrap();
        let now = time::OffsetDateTime::parse(
            "2026-11-12T12:00:00Z",
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap();
        let mut labeller = Labeller::new(
            Arc::clone(&workspace),
            FileSink::new(&stand.root.join("data")),
            settings,
            Arc::new(Model),
        )
        .with_feed(feed.clone());
        assert_eq!(labeller.pass(now).await.labelled, 2);
        wait_for_names(&store, "the labels did not reach the store", |n| {
            n.get("rivals").is_some_and(|n| n == "Compare the rivals")
                && n.get("plan").is_some_and(|n| n == "Plan the weekly review")
        })
        .await;

        let day = Day {
            label: "2026-11-10".into(),
            start: at("2026-11-10T00:00"),
            end: at("2026-11-11T00:00"),
        };
        let keys = |grouping| {
            let store = Arc::clone(&store);
            let day = day.clone();
            async move {
                store
                    .activity(std::slice::from_ref(&day), Kind::Both, grouping)
                    .await
                    .unwrap()
                    .groups
                    .into_iter()
                    .map(|g| g.key)
                    .collect::<Vec<_>>()
            }
        };
        let activities = keys(Grouping::Activity).await;
        assert!(
            activities.contains(&"Market analysis".to_owned()),
            "{activities:?}"
        );
        assert!(
            activities.contains(&"Roadmap planning".to_owned()),
            "{activities:?}"
        );
        let tasks = keys(Grouping::Task).await;
        assert!(
            tasks.iter().any(|k| k.starts_with("Compare the rivals")),
            "{tasks:?}"
        );
        assert!(
            tasks
                .iter()
                .any(|k| k.starts_with("Plan the weekly review")),
            "{tasks:?}"
        );
        task.abort();
        let _ = task.await;
        store.close().await;
        stand.finish().await;
    }

    /// The feed reads `findings.json` from the workspace: at the start, when it changes, and not
    /// when it is half written; a record that comes in live is assigned by what it read.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "starts PostgreSQL; run with --ignored"]
    async fn the_feed_follows_the_file_of_the_findings() {
        use construct_agent::activity::{FINDINGS_POLL, Feed};
        use construct_agent::workspace::Workspace;
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        let stand = Stand::new("act-findings-feed").await;
        let store = Arc::new(stand.store().await);
        let workspace = Arc::new(Workspace::open(&stand.root.join("data")).unwrap());
        workspace.write("findings.json", FINDINGS).unwrap();
        let feed = Feed::new();
        feed.watch_findings(Arc::clone(&workspace));
        let files = sink(&stand);
        let task = {
            let (feed, store) = (feed.clone(), Arc::clone(&store));
            tokio::spawn(async move { feed.run(&store, &files).await })
        };
        let wait = |what: &'static str, done: Done| {
            let store = Arc::clone(&store);
            async move {
                let start = Instant::now();
                loop {
                    if done(&by_name(&store.sessions().await.unwrap())) {
                        return;
                    }
                    assert!(start.elapsed() < Duration::from_secs(30), "{what}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        };

        // The file as it was at the start is applied to the sessions built from the records.
        wait(
            "the findings were not read at the start",
            Box::new(|s| {
                s.get("shop")
                    .is_some_and(|s| s.ticket == "PLAT-12" && s.area == "PLAT")
            }),
        )
        .await;

        // A record that comes in live lands on its tracker's ticket.
        let live = Place {
            name: "shop-live",
            folder: "/w/shop",
            branch: "feature/BLOG-3-copy",
            named: &[("PLAT-30", 1)],
        };
        feed.recorder()(&said(&live, 40));
        wait(
            "a live record was not assigned by the findings",
            Box::new(|s| s.get("shop-live").is_some_and(|s| s.ticket == "PLAT-30")),
        )
        .await;

        // A change of the file moves the lab, and only the lab.
        let moved = FINDINGS.replace(
            r#""tracker": "", "project": "", "repository": "git@git.example.test:team/lab.git""#,
            r#""tracker": "beta", "project": "BLOG", "repository": "git@git.example.test:team/lab.git""#,
        );
        workspace.write("findings.json", &moved).unwrap();
        wait(
            "the changed findings were not read",
            Box::new(|s| s.get("lab").is_some_and(|s| s.area == "BLOG")),
        )
        .await;

        // A half written file leaves what was read in place.
        workspace
            .write("findings.json", "{\"mappings\": [")
            .unwrap();
        // Two more reads of the file, so that one began after the write.
        let reads = feed.findings_reads();
        let limit = Instant::now() + 6 * FINDINGS_POLL;
        while feed.findings_reads() < reads + 2 {
            assert!(Instant::now() < limit, "the feed did not read the file");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let kept = by_name(&store.sessions().await.unwrap());
        assert_eq!(kept["lab"].area, "BLOG");
        assert_eq!(kept["shop"].area, "PLAT");

        // A file that is gone means no findings.
        workspace.remove_all("findings.json").unwrap();
        wait(
            "a missing file was not read as no findings",
            Box::new(|s| s.get("shop").is_some_and(|s| s.area.is_empty())),
        )
        .await;

        task.abort();
        let _ = task.await;
        store.close().await;
        stand.finish().await;
    }
}
