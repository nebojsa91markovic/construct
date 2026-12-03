//! The agent's own source for the sync commands: the facts from the Construct host, the chats of
//! the chat, the dashboard document and the activity store.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::sync::{ChatRead, Data, FactsRead, ProfileRead, Reason, chat_read};
use crate::chat::from_phone::{Push, Taken};
use crate::chat::{Chat, Link};
use crate::dashboard::Source;
use crate::dashboard_document::Dashboard;
use crate::dashboard_numbers::{Data as Activity, Numbers};
use crate::host::loopback_agent;

const TIMEOUT: Duration = Duration::from_secs(5);
const PAGE: usize = 100;
/// The most pages of facts read in one go; a person with more is not copied whole.
const MAX_PAGES: usize = 200;
/// The most nodes of the profile sent; the profile is cut there, in the order the gear lists it.
pub const MAX_NODES: usize = 1000;
/// How long the profile may take to read; a read that takes longer is an error, and the phone asks
/// again.
const PROFILE_TIME: Duration = Duration::from_secs(30);

/// What the agent has to give.
pub struct Live {
    pub chat: Chat,
    pub link: Link,
    pub dashboard: Option<Dashboard>,
    pub numbers: Option<Numbers>,
}

impl Live {
    fn page(&self, query: &str) -> Result<Value, Reason> {
        self.get(&format!("facts?{query}"))?
            .ok_or("facts unavailable")
    }

    /// The JSON of a route of the person; `None` when the gear has no such route or node (404).
    fn get(&self, route: &str) -> Result<Option<Value>, Reason> {
        let connection = self.link.get().ok_or("facts unavailable")?;
        let mut response = loopback_agent(TIMEOUT)
            .get(&connection.subject_url(route))
            .header("Authorization", format!("Bearer {}", connection.token))
            .call()
            .map_err(|_| "facts unavailable")?;
        match response.status().as_u16() {
            200 => {}
            404 => return Ok(None),
            _ => return Err("facts unavailable"),
        }
        let text = response
            .body_mut()
            .read_to_string()
            .map_err(|_| "facts unavailable")?;
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|_| "facts unavailable")
    }

    fn profile(&self) -> Result<ProfileRead, Reason> {
        read_profile(&|route| self.get(route), PROFILE_TIME)
    }
}

/// The nodes of the profile and the read of each, through `get` (a route of the person to its
/// JSON, `None` for a 404).
///
/// A gear without the route gives no profile, and the profile is cut at [`MAX_NODES`], in the
/// order the gear lists it; both are the same on every read, so the token can stand for them. A node
/// that is gone (404) is left out. Anything that could be otherwise on the next read (an error of
/// the profile or of a node, or the profile taking longer than `time`) is an error, never a copy
/// with a gap: the phone would keep the gap under the same token. The phone asks again.
///
/// # Errors
/// With a fixed reason when the profile cannot be read in full now.
#[doc(hidden)]
pub fn read_profile(
    get: &dyn Fn(&str) -> Result<Option<Value>, Reason>,
    time: Duration,
) -> Result<ProfileRead, Reason> {
    let mut read = ProfileRead::default();
    let Some(body) = get("profile")? else {
        return Ok(read);
    };
    for category in body["categories"].as_array().into_iter().flatten() {
        read.nodes
            .extend(category["facts"].as_array().cloned().unwrap_or_default());
    }
    read.nodes.truncate(MAX_NODES);
    let started = Instant::now();
    let mut gone = BTreeSet::new();
    for node in &read.nodes {
        let Some(id) = node["fact_id"].as_str() else {
            continue;
        };
        if started.elapsed() > time {
            return Err("facts unavailable");
        }
        match get(&format!("profile/nodes/{}", encoded(id)))? {
            Some(detail) => {
                read.details.insert(id.to_owned(), detail);
            }
            // Forgotten since the list was read: gone from this copy too.
            None => {
                gone.insert(id.to_owned());
            }
        }
    }
    read.nodes
        .retain(|node| !node["fact_id"].as_str().is_some_and(|id| gone.contains(id)));
    Ok(read)
}

fn encoded(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

fn version_of(body: &Value) -> Option<u64> {
    body.get("version").and_then(Value::as_u64)
}

impl Data for Live {
    fn facts(&self) -> Result<FactsRead, Reason> {
        let mut read = FactsRead::default();
        let mut cursor: Option<String> = None;
        for page in 0..MAX_PAGES {
            let query = match &cursor {
                None => format!("limit={PAGE}"),
                Some(c) => format!("limit={PAGE}&cursor={}", encoded(c)),
            };
            let body = self.page(&query)?;
            if page == 0 {
                read.version = version_of(&body);
            }
            read.facts.extend(
                body.get("items")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
            );
            cursor = body
                .get("page_info")
                .and_then(|p| p.get("next_cursor"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            if cursor.is_none() {
                read.profile = self.profile()?;
                return Ok(read);
            }
        }
        Err("facts unavailable")
    }

    fn facts_version(&self) -> Result<Option<u64>, Reason> {
        Ok(version_of(&self.page("limit=1")?))
    }

    fn chats(&self) -> Result<Vec<ChatRead>, Reason> {
        let stored = self.chat.conversations().map_err(|_| "chats unavailable")?;
        let line = |name: &str, arguments: &str| self.chat.tool_line(name, arguments);
        Ok(stored
            .into_iter()
            .filter_map(|(id, records)| chat_read(id, &records, &line))
            .collect())
    }

    fn take_chat(&self, push: &Push) -> Result<Taken, Reason> {
        self.chat.take_from_phone(push)
    }

    fn delete_chat(&self, id: &str, time: &str) -> Result<(), Reason> {
        self.chat.delete_from_phone(id, time).map(|_| ())
    }

    fn document(&self) -> Result<Option<Value>, Reason> {
        let Some(dashboard) = &self.dashboard else {
            return Ok(None);
        };
        let document = dashboard.to_json()["document"].clone();
        Ok((!document.is_null()).then_some(document))
    }

    fn activity(&self, source: Source) -> Result<Activity, Reason> {
        self.numbers
            .as_ref()
            .ok_or("the activity time could not be read")?
            .read_data(source)
    }
}
