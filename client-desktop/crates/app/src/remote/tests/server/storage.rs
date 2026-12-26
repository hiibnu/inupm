//! The files of the small server, and its search. It checks what comes as
//! section 24 of `backend/docs/ARCHITECTURE.md` says.

use std::collections::{BTreeMap, HashMap};

use inupm_protocol::files::{PART, PART_HASH, part_size, parts};
use serde_json::{Value, json};

use super::{Answer, GENERAL, NOW, World, refused};
use crate::remote::sha256::sha256;

pub struct Stored {
    pub name: String,
    pub size: u64,
    pub purpose: String,
    pub parts: BTreeMap<u32, Vec<u8>>,
    pub is_used: bool,
}

impl Stored {
    fn missing(&self) -> Vec<u32> {
        let all = u32::try_from(parts(self.size)).expect("few parts");
        (0..all).filter(|it| !self.parts.contains_key(it)).collect()
    }

    pub fn bytes(&self) -> Vec<u8> {
        self.parts.values().flatten().copied().collect()
    }

    /// Only a PNG counts as a picture here.
    fn picture(&self) -> Option<Value> {
        let head = self.parts.get(&0)?;
        let side = |at: usize| Some(u32::from_be_bytes(head.get(at..at + 4)?.try_into().ok()?));
        head.starts_with(b"\x89PNG").then_some(())?;
        Some(json!({ "width": side(16)?, "height": side(20)? }))
    }

    pub fn record(&self, id: u64) -> Value {
        let mut file = json!({ "id": id, "name": self.name, "size": self.size });
        if let Some(picture) = self.picture() {
            file["picture"] = picture;
        }
        file
    }
}

#[derive(Default)]
pub struct Storage {
    pub files: BTreeMap<u64, Stored>,
    /// Every part that arrived, with its file.
    pub puts: Vec<(u64, u32)>,
    pub dropped: Vec<u64>,
    /// Every download, with the range that was asked for.
    pub gets: Vec<(u64, Option<String>)>,
    pub is_full: bool,
    /// Turns the next message with files down.
    pub refuses: bool,
    /// So many parts and downloads break before their end.
    pub cut_puts: u32,
    /// Later parts never arrive.
    pub cut_from: Option<u32>,
    pub cut_gets: u32,
    pub searches: Vec<Value>,
}

/// What goes over the wire apart from JSON.
pub enum Raw {
    Json(Answer),
    Bytes {
        status: u16,
        length: usize,
        bytes: Vec<u8>,
    },
    /// The line breaks without an answer.
    Cut,
}

impl World {
    /// A message of the second member that brings a file.
    pub fn share(&mut self, workspace: u64, id: u64, name: &str, bytes: &[u8]) {
        let size = PART.try_into().expect("small");
        let parts = (0..).zip(bytes.chunks(size).map(<[u8]>::to_vec));
        let stored = Stored {
            name: name.into(),
            size: bytes.len() as u64,
            purpose: "message".into(),
            parts: parts.collect(),
            is_used: true,
        };
        let file = stored.record(id);
        self.storage.files.insert(id, stored);
        let company = self.companies.get_mut(&workspace).expect("a workspace");
        let position = company.messages.len() + 1;
        let message = json!({ "record": "message", "id": id + 1, "conversation": GENERAL,
            "position": position, "author": 2, "at": NOW, "files": [file],
            "content": { "type": "text", "body": "", "is_edited": false } });
        company.messages.push(message.clone());
        self.tell(workspace, &json!([message]));
    }

    /// The second member takes the files of a message away again.
    pub fn unshare(&mut self, workspace: u64, message: u64) {
        let company = self.companies.get_mut(&workspace).expect("a workspace");
        let mut all = company.messages.iter_mut();
        let message = all
            .find(|it| it["id"] == json!(message))
            .expect("a message");
        message["files"] = json!([]);
        message["content"]["body"] = json!("tanpa berkas");
        let message = message.clone();
        self.tell(workspace, &json!([message]));
    }

    /// The files of a message, or nothing if one may not go with it.
    pub(super) fn take_files(&mut self, wanted: &Value, purpose: &str) -> Option<Vec<Value>> {
        let ids: Vec<_> = wanted
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
            .collect();
        let mut records = Vec::new();
        for id in ids {
            let file = self.storage.files.get_mut(&id)?;
            if file.is_used || file.purpose != purpose || !file.missing().is_empty() {
                return None;
            }
            file.is_used = true;
            records.push(file.record(id));
        }
        Some(records)
    }

    /// Whether one may see a file: the channel has it, or it is a photo or an
    /// emoji.
    fn is_visible(&self, workspace: u64, id: u64) -> bool {
        let messages = self.companies[&workspace].messages.iter();
        let mut files = messages.flat_map(|it| it["files"].as_array().into_iter().flatten());
        let is_open = !self.closed.contains(&workspace);
        let is_sent = is_open && files.any(|it| it["id"] == json!(id));
        let stored = &self.storage.files[&id];
        is_sent || stored.is_used && stored.purpose != "message"
    }

    fn state(&self, id: u64) -> Answer {
        let missing = self.storage.files[&id].missing();
        (200, json!({ "id": id, "missing": missing }))
    }

    /// Answers whatever has to do with files.
    pub(super) fn answer_raw(
        &mut self,
        asked: &str,
        session: &str,
        headers: &HashMap<String, String>,
        body: &[u8],
    ) -> Option<Raw> {
        let words: Vec<_> = asked.split(['/', ' ']).collect();
        let (method, workspace, id, rest) = match words[..] {
            [
                method,
                "",
                "v1",
                "workspaces",
                workspace,
                "files",
                ref rest @ ..,
            ] => {
                let id = rest.first().and_then(|it| it.parse::<u64>().ok());
                (method, workspace, id, rest.get(1..).unwrap_or_default())
            }
            _ => return None,
        };
        if self.planned.get(asked).is_some_and(|it| !it.is_empty()) {
            return None;
        }
        let workspace: u64 = workspace.parse().expect("an ID");
        let gone = || Some(Raw::Json(refused(404, "unavailable")));
        let Some(email) = self.sessions.get(session).cloned() else {
            return Some(Raw::Json(refused(401, "signed_out")));
        };
        if self.active_in(workspace, &email).is_none() {
            return gone();
        }
        let Some(id) = id else {
            let new: Value = serde_json::from_slice(body).expect("a new file");
            return Some(Raw::Json(self.begin(&new)));
        };
        let answer = match (method, rest) {
            ("DELETE", ["upload"]) => {
                self.storage.dropped.push(id);
                self.storage.files.remove(&id);
                (200, json!({}))
            }
            _ if !self.storage.files.contains_key(&id) => return gone(),
            ("GET", ["upload"]) => self.state(id),
            ("PUT", ["parts", number]) => {
                if self.storage.cut_puts > 0 {
                    self.storage.cut_puts -= 1;
                    return Some(Raw::Cut);
                }
                let number: u32 = number.parse().expect("a number");
                if self.storage.cut_from.is_some_and(|it| number >= it) {
                    return Some(Raw::Cut);
                }
                let file = self.storage.files.get_mut(&id).expect("it is there");
                let is_right = part_size(file.size, number) == Some(body.len() as u64)
                    && headers.get(PART_HASH) == Some(&sha256(body));
                if !is_right {
                    return Some(Raw::Json(refused(400, "malformed")));
                }
                self.storage.puts.push((id, number));
                file.parts.insert(number, body.to_vec());
                self.state(id)
            }
            ("GET", []) => {
                if !self.is_visible(workspace, id) {
                    return gone();
                }
                return Some(self.bring(id, headers.get("range")));
            }
            _ => return gone(),
        };
        Some(Raw::Json(answer))
    }

    fn begin(&mut self, new: &Value) -> Answer {
        let id = new["id"].as_u64().expect("an ID");
        let size = new["size"].as_u64().expect("a size");
        if let Some(known) = self.storage.files.get(&id) {
            return if known.is_used || known.size != size {
                refused(409, "changed")
            } else {
                self.state(id)
            };
        }
        if self.storage.is_full {
            return refused(507, "over_quota");
        }
        let text = |key: &str| new[key].as_str().expect("a text").to_owned();
        let stored = Stored {
            name: text("name"),
            size,
            purpose: text("purpose"),
            parts: BTreeMap::new(),
            is_used: false,
        };
        self.storage.files.insert(id, stored);
        self.state(id)
    }

    fn bring(&mut self, id: u64, range: Option<&String>) -> Raw {
        self.storage.gets.push((id, range.cloned()));
        let from = range.map(|it| {
            let from = it
                .strip_prefix("bytes=")
                .and_then(|it| it.strip_suffix('-'));
            from.expect("up to the end").parse().expect("a number")
        });
        let mut bytes = self.storage.files[&id].bytes().split_off(from.unwrap_or(0));
        let length = bytes.len();
        if self.storage.cut_gets > 0 {
            self.storage.cut_gets -= 1;
            bytes.truncate(length / 2);
        }
        Raw::Bytes {
            status: if from.is_some() { 206 } else { 200 },
            length,
            bytes,
        }
    }

    /// Looks for every word in the channel. A page has two results.
    pub(super) fn search(&mut self, workspace: u64, what: &str, asked: &Value) -> Answer {
        self.storage.searches.push(asked.clone());
        let typed = asked["words"].as_str().unwrap_or_default().to_lowercase();
        let words: Vec<_> = typed.split_whitespace().collect();
        let company = &self.companies[&workspace];
        let before = asked["before"]["message"].as_u64().unwrap_or(u64::MAX);
        let messages = company.messages.iter().rev();
        let messages: Vec<_> = messages
            .filter(|_| !self.closed.contains(&workspace))
            .collect();
        let fits = |text: &str| words.iter().all(|it| text.to_lowercase().contains(it));
        let found: Vec<_> = if what == "messages" {
            let body = |it: &Value| {
                it["content"]["body"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            };
            let found = messages.into_iter().filter(|it| fits(&body(it)));
            found.map(|it| (it["id"].clone(), it.clone())).collect()
        } else {
            let files = messages.into_iter().flat_map(|message| {
                let files = message["files"].as_array().into_iter().flatten();
                files.map(move |file| (message, file))
            });
            let files = files.filter(|(_, file)| fits(file["name"].as_str().expect("a name")));
            let files = files.map(|(message, file)| {
                let place = json!({ "conversation": GENERAL, "message": message["id"] });
                let found = json!({ "file": file, "place": place, "by": message["author"],
                    "at": message["at"] });
                (message["id"].clone(), found)
            });
            files.collect()
        };
        let count = if before == u64::MAX { found.len() } else { 0 };
        let mut left = found
            .into_iter()
            .filter(|(id, _)| id.as_u64().expect("an ID") < before);
        let page: Vec<_> = left.by_ref().take(2).collect();
        let mut answer = json!({ "count": count });
        if left.next().is_some() {
            let (message, last) = page.last().expect("two");
            answer["next"] = json!({ "at": last["at"], "message": message,
                "file": last["file"]["id"] });
        }
        answer[what] = page.into_iter().map(|(_, it)| it).collect();
        (200, answer)
    }
}
