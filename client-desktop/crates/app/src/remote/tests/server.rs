//! A small server on this computer, as far as `backend/docs/ARCHITECTURE.md`,
//! sections 13 to 18, 20, and 23 to 26, describes one. It is strict about sessions, addresses,
//! and invitations, and does everything else in the simplest way.

mod attendance;
mod calls;
mod devices;
mod hooks;
mod leave;
mod meetings;
mod sales;
mod storage;
pub mod updates;
mod wire;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    thread,
};

use inupm_protocol::Secret;
use serde_json::{Value, json};

use super::super::Address;
pub use attendance::TODAY;
pub use calls::CALL;
use calls::Talk;
pub use hooks::ADDRESS;
use hooks::Hook;
use storage::Storage;
pub use storage::Stored;
use wire::serve;

pub const CODE: &str = "482913";
const NOW: u64 = 1_798_260_612_846;
const GENERAL: u64 = 1;
/// The IDs of old messages follow their positions from here.
pub const OLD: u64 = 10_000;
/// Messages that come at once.
pub const PAGE: u64 = 50;

type Answer = (u16, Value);

/// A workspace. The events are what a connection that comes later still needs.
struct Company {
    name: String,
    members: Vec<Value>,
    messages: Vec<Value>,
    /// The records of planned meetings, by their ID.
    meetings: BTreeMap<u64, Value>,
    /// How far everyone read before the test.
    seen: u64,
    seq: u64,
    events: Vec<(u64, Value)>,
    link: Option<String>,
    holidays: BTreeMap<i64, Value>,
}

pub struct Offer {
    pub id: u64,
    pub token: String,
    pub email: String,
    pub access: &'static str,
    pub workspace: u64,
    pub is_open: bool,
}

struct Live {
    workspace: u64,
    session: String,
    news: Sender<Value>,
    socket: TcpStream,
}

#[expect(clippy::struct_excessive_bools, reason = "each is a choice of a test")]
#[derive(Default)]
pub struct World {
    companies: BTreeMap<u64, Company>,
    /// The address of each member, by workspace and member.
    people: HashMap<(u64, u64), String>,
    pub offers: Vec<Offer>,
    /// The address and the wrong tries of each attempt.
    attempts: HashMap<String, (String, u8)>,
    pub sessions: HashMap<String, String>,
    pub ended: HashSet<String>,
    /// The session of each device, and what it says about itself.
    devices: Vec<(String, Value)>,
    /// Whether people can only join workspaces.
    pub is_closed: bool,
    made: HashMap<String, u64>,
    google: Option<(Value, String)>,
    pub batches: Vec<(u64, Value)>,
    pub log: Vec<String>,
    /// Answers to these wait.
    held: HashSet<String>,
    /// The next answers to these.
    planned: HashMap<String, Vec<Answer>>,
    /// Whether it also knows histories in parts, who writes, and who is there.
    pub is_talking: bool,
    /// Whether it has files, photos, emoji, and a search as well.
    pub has_files: bool,
    pub storage: Storage,
    /// Whether it has LiveKit as well.
    pub has_calls: bool,
    /// Whether managers can read what people did.
    pub has_audit: bool,
    /// Whether meetings can be planned.
    pub has_meetings: bool,
    /// Whether repositories at GitHub can be connected.
    pub has_apps: bool,
    hooks: Vec<Hook>,
    /// Whether managers set holidays and quotas of leave.
    pub has_leave_rules: bool,
    /// Whether people can check in.
    pub has_attendance: bool,
    /// The marks of a member, by their day.
    attended: BTreeMap<(u64, u64), BTreeMap<i32, Vec<Value>>>,
    /// Deals, if it has any.
    pub sales: Option<sales::Book>,
    /// What people said about the only project, if it has one.
    pub updates: Option<updates::Log>,
    talks: Vec<Talk>,
    /// The latest stay of anyone in a call.
    stays: u64,
    /// What was asked about calls, with the last word of the path.
    pub asked: Vec<(String, Value)>,
    /// Workspaces whose channel nobody sees any more.
    closed: HashSet<u64>,
    pub online: Vec<u64>,
    /// What the application said over the open connection.
    pub loads: Vec<Value>,
    pub typed: Vec<Value>,
    is_down: bool,
    lives: Vec<Live>,
    next: u64,
}

pub struct FakeServer {
    pub address: Address,
    world: Arc<Mutex<World>>,
    is_over: Arc<AtomicBool>,
}

fn refused(status: u16, error: &str) -> Answer {
    (status, json!({ "error": error }))
}

fn is_active(member: &Value) -> bool {
    member["is_active"] == json!(true)
}

impl World {
    fn secret(&mut self) -> String {
        self.next += 1;
        let mut bytes = [7; 32];
        bytes[..8].copy_from_slice(&self.next.to_be_bytes());
        Secret::from_bytes(bytes).reveal()
    }

    pub fn found(&mut self, id: u64, name: &str, owner: &str, person: &str) {
        let company = Company {
            name: name.into(),
            members: Vec::new(),
            messages: Vec::new(),
            meetings: BTreeMap::new(),
            seen: 0,
            seq: 5,
            events: Vec::new(),
            link: None,
            holidays: BTreeMap::new(),
        };
        self.companies.insert(id, company);
        self.add_member(id, owner, person, "owner");
    }

    pub fn add_member(&mut self, workspace: u64, email: &str, name: &str, access: &str) -> u64 {
        let company = self.companies.get_mut(&workspace).expect("a workspace");
        let id = company.members.len() as u64 + 1;
        let member = json!({ "record": "member", "id": id, "name": name, "job": "",
            "access": access, "is_active": true });
        company.members.push(member.clone());
        self.people.insert((workspace, id), email.into());
        let channel = channel_record(company);
        self.tell(workspace, &json!([member, channel]));
        id
    }

    /// Makes another link and returns the end of it.
    pub fn renew(&mut self, workspace: u64) -> String {
        let token = self.secret();
        let company = self.companies.get_mut(&workspace).expect("a workspace");
        company.link = Some(token.clone());
        token
    }

    pub fn invite(&mut self, workspace: u64, email: &str, access: &'static str) -> String {
        let token = self.secret();
        self.offers.push(Offer {
            id: 900 + self.next,
            token: token.clone(),
            email: email.into(),
            access,
            workspace,
            is_open: true,
        });
        token
    }

    fn tell(&mut self, workspace: u64, records: &Value) {
        self.tell_all(workspace, records, &json!([]));
    }

    fn tell_all(&mut self, workspace: u64, records: &Value, removed: &Value) {
        let company = self.companies.get_mut(&workspace).expect("a workspace");
        let from = company.seq;
        company.seq += 1;
        let frame = json!({ "frame": "delivery", "from": from, "to": from + 1,
            "records": records, "removed": removed });
        company.events.push((from, frame.clone()));
        for live in self.lives.iter().filter(|it| it.workspace == workspace) {
            // An error means that this one is gone.
            _ = live.news.send(frame.clone());
        }
    }

    /// Nobody sees the channel any more.
    pub fn close(&mut self, workspace: u64) {
        self.closed.insert(workspace);
        let company = self.companies.get_mut(&workspace).expect("a workspace");
        let from = company.seq;
        company.seq += 1;
        let frame = json!({ "frame": "delivery", "from": from, "to": from + 1,
            "lost": [{ "scope": "conversation", "id": GENERAL }] });
        company.events.push((from, frame.clone()));
        for live in self.lives.iter().filter(|it| it.workspace == workspace) {
            // An error means that this one is gone.
            _ = live.news.send(frame.clone());
        }
    }

    /// As when an administrator deactivates someone.
    pub fn remove(&mut self, workspace: u64, member: u64) {
        let ix = usize::try_from(member - 1).expect("a small number");
        let company = self.companies.get_mut(&workspace).expect("a workspace");
        company.members[ix]["is_active"] = json!(false);
        let email = self.people[&(workspace, member)].clone();
        let whose = |live: &Live| self.sessions.get(&live.session) == Some(&email);
        for live in self
            .lives
            .iter()
            .filter(|it| it.workspace == workspace && whose(it))
        {
            _ = live
                .news
                .send(json!({ "frame": "goodbye", "reason": "removed" }));
        }
    }

    /// As when a session is ended from elsewhere, or is too old.
    pub fn end_sessions_of(&mut self, email: &str) {
        let gone: Vec<_> = self.sessions.iter().filter(|it| it.1 == email).collect();
        let gone: Vec<_> = gone.into_iter().map(|it| it.0.clone()).collect();
        for token in gone {
            self.end(&token);
        }
    }

    fn end(&mut self, token: &str) {
        self.sessions.remove(token);
        self.ended.insert(token.into());
        for live in self.lives.iter().filter(|it| it.session == token) {
            _ = live
                .news
                .send(json!({ "frame": "goodbye", "reason": "signed_out" }));
        }
    }

    /// Something that has no number, for everyone who listens.
    pub fn whisper(&self, frame: &Value) {
        for live in &self.lives {
            // An error means that this one is gone.
            _ = live.news.send(frame.clone());
        }
    }

    /// Fills the channel, as if the second member had written for long.
    pub fn talk(&mut self, workspace: u64, count: u64) {
        let company = self.companies.get_mut(&workspace).expect("a workspace");
        for position in 1..=count {
            company
                .messages
                .push(json!({ "record": "message", "id": OLD + position,
                "conversation": GENERAL, "position": position, "author": 2, "at": NOW + position,
                "content": { "type": "text", "body": format!("Kata {position}"),
                    "is_edited": false } }));
        }
        company.seen = count;
    }

    /// The answer to a question for a part of the channel.
    fn page(&self, workspace: u64, request: &Value, load: &Value) -> Value {
        let company = &self.companies[&workspace];
        let count = company.messages.len() as u64;
        if load["message"].as_u64().is_some_and(|it| it > OLD + count) {
            return json!({ "frame": "page", "request": request, "at": company.seq });
        }
        let from_end = count.saturating_sub(PAGE) + 1;
        let (from, to) = match load["load"].as_str() {
            Some("latest") => (from_end, None),
            Some("earlier") => {
                let before = load["before"].as_u64().expect("a position");
                (before.saturating_sub(PAGE).max(1), Some(before - 1))
            }
            Some("later") => {
                let after = load["after"].as_u64().expect("a position");
                (after + 1, Some(after + PAGE))
            }
            Some("around") => {
                let at = load["message"].as_u64().expect("an ID") - OLD;
                (at.saturating_sub(PAGE / 2).max(1), Some(at + PAGE / 2))
            }
            other => panic!("nobody asks for {other:?} here"),
        };
        let to = to.filter(|to| *to < count);
        let mut stretch = json!({ "lane": load["lane"], "from": from });
        if let Some(to) = to {
            stretch["to"] = json!(to);
        }
        let records = company.messages.iter().filter(|it| {
            let position = it["position"].as_u64().expect("a position");
            position >= from && to.is_none_or(|to| position <= to)
        });
        json!({ "frame": "page", "request": request, "at": company.seq,
            "stretches": [stretch], "records": records.collect::<Vec<_>>() })
    }

    /// Takes what the application says and answers it.
    fn listen(&mut self, workspace: u64, frame: &Value, news: &Sender<Value>) {
        match frame["frame"].as_str() {
            Some("load") => {
                self.loads.push(frame["load"].clone());
                let page = self.page(workspace, &frame["request"], &frame["load"]);
                // An error means that this one is gone.
                _ = news.send(page);
            }
            Some("typing") => self.typed.push(frame["lane"].clone()),
            other => panic!("nobody says {other:?} here"),
        }
    }

    pub fn said(&self, workspace: u64) -> Vec<String> {
        let all = self.companies[&workspace].messages.iter();
        let bodies = all.map(|it| it["content"]["body"].as_str().unwrap_or_default().into());
        bodies.collect()
    }

    pub fn count(&self, asked: &str) -> usize {
        self.log.iter().filter(|it| *it == asked).count()
    }

    pub fn hold(&mut self, path: &str) {
        self.held.insert(path.into());
    }

    pub fn plan(&mut self, path: &str, status: u16, body: Value) {
        self.planned
            .entry(path.into())
            .or_default()
            .push((status, body));
    }

    fn active_in(&self, workspace: u64, email: &str) -> Option<u64> {
        let company = self.companies.get(&workspace)?;
        company.members.iter().find_map(|it| {
            let id = it["id"].as_u64()?;
            (is_active(it) && self.people.get(&(workspace, id))? == email).then_some(id)
        })
    }

    fn membership(&self, workspace: u64, member: u64) -> Value {
        let company = &self.companies[&workspace];
        let me = company.members.iter().find(|it| it["id"] == json!(member));
        json!({ "workspace": workspace, "member": member, "name": company.name,
            "people": company.members.iter().filter(|it| is_active(it)).count(),
            "access": me.expect("a member")["access"] })
    }

    fn invitation(&self, workspace: u64, id: Option<u64>, access: &str) -> Value {
        let company = &self.companies[&workspace];
        let mut told = json!({ "workspace": company.name, "by": company.members[0]["name"],
            "people": company.members.len(), "access": access });
        if let Some(id) = id {
            told["id"] = json!(id);
        }
        if access == "guest" {
            told["channel"] = json!("umum");
        }
        told
    }

    fn session(&self, email: &str) -> Value {
        let all = self.companies.keys();
        let own = all.filter_map(|id| Some(self.membership(*id, self.active_in(*id, email)?)));
        let offers = self
            .offers
            .iter()
            .filter(|it| it.is_open && it.email == email);
        let offers = offers.map(|it| self.invitation(it.workspace, Some(it.id), it.access));
        json!({ "account": { "email": email }, "memberships": own.collect::<Vec<_>>(),
            "invitations": offers.collect::<Vec<_>>(), "is_closed": self.is_closed })
    }

    fn let_in(&mut self, email: &str) -> Value {
        let token = self.secret();
        self.sessions.insert(token.clone(), email.into());
        self.devices.push((token.clone(), json!({})));
        json!({ "result": "signed_in", "token": token, "session": self.session(email) })
    }

    fn list(&self, workspace: u64) -> Value {
        let offers = self.offers.iter();
        let offers = offers.filter(|it| it.is_open && it.workspace == workspace);
        let waiting = offers.map(|it| {
            json!({ "id": it.id, "email": it.email, "access": it.access, "by": 1,
                "sent_at": NOW, "is_mailed": true, "expires_at": NOW * 2 })
        });
        let mut list = json!({ "waiting": waiting.collect::<Vec<_>>() });
        if let Some(token) = &self.companies[&workspace].link {
            let url = format!("https://kantor.example/i/{token}");
            list["link"] = json!({ "url": url, "expires_at": NOW * 2 });
        }
        list
    }

    fn sign_in(&mut self, path: &str, body: &Value) -> Option<Answer> {
        let text = |key: &str| body[key].as_str().unwrap_or_default().to_owned();
        Some(match path {
            "GET /v1/sign-in" => (200, json!({ "google": true })),
            "POST /v1/sign-in/code" => {
                let known = body["again"]
                    .as_str()
                    .filter(|it| self.attempts.contains_key(*it));
                let attempt = known.map_or_else(|| self.secret(), ToOwned::to_owned);
                let wrong = self.attempts.get(&attempt).map_or(0, |it| it.1);
                self.attempts
                    .insert(attempt.clone(), (text("email"), wrong));
                (200, json!({ "attempt": attempt }))
            }
            "POST /v1/sign-in/code/check" => {
                let attempt = text("attempt");
                let Some((email, wrong)) = self.attempts.get_mut(&attempt) else {
                    return Some((200, json!({ "result": "void" })));
                };
                if *email != text("email") || text("code") != CODE {
                    *wrong += 1;
                    let left = 5 - *wrong;
                    if left > 0 {
                        return Some((200, json!({ "result": "wrong", "left": left })));
                    }
                    self.attempts.remove(&attempt);
                    return Some((200, json!({ "result": "void" })));
                }
                let email = email.clone();
                self.attempts.remove(&attempt);
                (200, self.let_in(&email))
            }
            "POST /v1/sign-in/google" => {
                let code = self.secret();
                self.google = Some((body.clone(), code));
                (
                    200,
                    json!({ "url": "https://accounts.example/auth?state=1" }),
                )
            }
            "POST /v1/sign-in/google/finish" => {
                let asked = self.google.take();
                let is_right = asked.is_some_and(|(start, code)| {
                    start["verifier"] == body["verifier"] && body["code"] == json!(code)
                });
                if is_right {
                    (200, self.let_in("rani@kantor.example"))
                } else {
                    (200, json!({ "result": "failed" }))
                }
            }
            _ => return None,
        })
    }

    /// What the browser brings back to the port of the application.
    pub fn google_brings(&self) -> (u16, String) {
        let (start, code) = self.google.as_ref().expect("someone asked");
        let port = start["port"].as_u64().and_then(|it| it.try_into().ok());
        let tag = start["tag"].as_str().expect("a tag");
        (port.expect("a port"), format!("/google/{tag}?code={code}"))
    }

    fn answer(&mut self, path: &str, session: &str, body: &Value) -> Answer {
        if let Some(planned) = self.planned.get_mut(path).filter(|it| !it.is_empty()) {
            return planned.remove(0);
        }
        if let Some(answer) = self.sign_in(path, body) {
            return answer;
        }
        let Some(email) = self.sessions.get(session).cloned() else {
            return refused(401, "signed_out");
        };
        let parts: Vec<_> = path.split(['/', ' ']).skip(3).collect();
        match parts[..] {
            ["session"] => (200, self.session(&email)),
            ["devices", ref rest @ ..] => self.answer_device(session, &email, rest, body),
            ["sign-out"] => {
                self.end(session);
                (200, json!({}))
            }
            ["workspaces"] => {
                let key = body["key"].as_str().expect("a key").to_owned();
                let id = self.made.get(&key).copied().unwrap_or_else(|| {
                    let id = (1 << 31) + 500 + self.made.len() as u64;
                    let text = |key: &str| body[key].as_str().expect("a text").to_owned();
                    self.found(id, &text("name"), &email, &text("person"));
                    self.made.insert(key, id);
                    id
                });
                (200, self.membership(id, 1))
            }
            ["invitations", what] => self.answer_invited(what, &email, body),
            ["workspaces", id, ref rest @ ..] => {
                let id = id.parse().expect("an ID");
                let Some(me) = self.active_in(id, &email) else {
                    return refused(404, "unavailable");
                };
                self.answer_member(id, me, rest, body)
            }
            _ => refused(404, "unavailable"),
        }
    }

    fn answer_invited(&mut self, what: &str, email: &str, body: &Value) -> Answer {
        let means = &body["invitation"];
        let token = body["token"].as_str().or(means["token"].as_str());
        let id = body["id"].as_u64().or(means["id"].as_u64());
        let offer = self.offers.iter_mut().find(|it| {
            let is_meant = Some(it.id) == id || Some(it.token.as_str()) == token;
            is_meant && it.is_open && it.email == email
        });
        if what == "decline" {
            if let Some(offer) = offer {
                offer.is_open = false;
            }
            return (200, json!({}));
        }
        let of_link = self
            .companies
            .iter()
            .find(|it| it.1.link.as_deref() == token);
        let of_link = of_link.filter(|_| token.is_some()).map(|it| *it.0);
        let (workspace, access) = match (&offer, of_link) {
            (Some(offer), _) => (offer.workspace, offer.access),
            (None, Some(workspace)) => (workspace, "member"),
            _ => return refused(404, "unavailable"),
        };
        if what == "look" {
            return (200, self.invitation(workspace, None, access));
        }
        if let Some(offer) = offer {
            offer.is_open = false;
        }
        let was_here = self
            .people
            .iter()
            .any(|it| it.0.0 == workspace && it.1 == email);
        let me = match self.active_in(workspace, email) {
            Some(me) => me,
            None if was_here => return refused(404, "unavailable"),
            None => {
                let person = body["person"].as_str().expect("a name").to_owned();
                self.add_member(workspace, email, &person, access)
            }
        };
        (200, self.membership(workspace, me))
    }

    fn answer_member(&mut self, id: u64, me: u64, rest: &[&str], body: &Value) -> Answer {
        let offers = self.capabilities();
        let is_talking = self.is_talking;
        let company = self.companies.get_mut(&id).expect("a workspace");
        match rest {
            ["calls", what] => self.answer_call(id, me, what, body),
            ["search", what] => self.search(id, what, body),
            ["snapshot"] => {
                let mut told = snapshot(id, me, company, is_talking, &offers);
                if let (Some(_), Some(all)) = (&self.updates, told["scopes"].as_array_mut()) {
                    all.push(updates::project());
                }
                (200, told)
            }
            ["commands"] => {
                self.batches.push((id, body.clone()));
                let mut outcome = json!({ "result": "accepted" });
                for command in body["commands"].as_array().expect("commands") {
                    outcome = self.obey(id, me, command).unwrap_or(outcome);
                }
                let seq = self.companies[&id].seq;
                (
                    200,
                    json!({ "id": body["id"], "epoch": epoch(id), "seq": seq,
                    "outcome": outcome }),
                )
            }
            ["attendance", rest @ ..] => self.answer_attendance(id, me, rest, body),
            ["hooks", rest @ ..] => self.answer_hook(id, me, rest, body),
            ["sales", rest @ ..] => self.answer_sales(id, me, rest, body),
            ["projects", _, rest @ ..] => self.answer_updates(me, rest, body),
            ["invitations", rest @ ..] => {
                let access = &company.members[usize::try_from(me - 1).expect("small")]["access"];
                if !matches!(access.as_str(), Some("owner" | "admin")) {
                    return refused(404, "unavailable");
                }
                match rest {
                    [] if body.is_null() => {}
                    [] => return (200, self.ask_in(id, body)),
                    ["link"] => {
                        let is_on = body["to"] != "off";
                        let token = is_on.then(|| self.secret());
                        self.companies.get_mut(&id).expect("a workspace").link = token;
                    }
                    [which, "withdraw"] => {
                        let which: u64 = which.parse().expect("an ID");
                        let mut all = self.offers.iter_mut();
                        let Some(offer) = all.find(|it| it.id == which && it.is_open) else {
                            return refused(404, "unavailable");
                        };
                        offer.is_open = false;
                    }
                    _ => return (429, json!({ "error": "too_many", "wait": 60 })),
                }
                (200, self.list(id))
            }
            _ => refused(404, "unavailable"),
        }
    }

    fn ask_in(&mut self, workspace: u64, body: &Value) -> Value {
        let access = match body["access"].as_str() {
            Some("guest") => "guest",
            Some("admin") => "admin",
            _ => "member",
        };
        if (access == "guest") != body["channel"].is_u64() {
            return json!({ "result": "no_channel" });
        }
        let emails = body["emails"].as_array().expect("addresses");
        let emails: Vec<_> = emails.iter().filter_map(Value::as_str).collect();
        for email in &emails {
            let mut all = self.people.iter();
            if all.any(|it| it.0.0 == workspace && it.1 == email) {
                return json!({ "result": "member", "email": email });
            }
            let mut all = self.offers.iter().filter(|it| it.is_open);
            if all.any(|it| it.workspace == workspace && it.email == *email) {
                return json!({ "result": "waiting", "email": email });
            }
        }
        for email in emails {
            self.invite(workspace, email, access);
        }
        let mut list = self.list(workspace);
        list["result"] = json!("sent");
        list
    }

    /// Returns why not.
    pub fn obey(&mut self, workspace: u64, me: u64, command: &Value) -> Option<Value> {
        let refusal = |reason: &str| json!({ "result": "refused", "command": 0, "reason": reason });
        let mut files = Vec::new();
        match command["command"].as_str() {
            Some("send_message")
                if command["files"][0].is_u64() && std::mem::take(&mut self.storage.refuses) =>
            {
                return Some(refusal("invalid"));
            }
            Some("send_message") => match self.take_files(&command["files"], "message") {
                Some(taken) => files = taken,
                None => return Some(refusal("unavailable")),
            },
            Some("change_profile") if command["to"]["field"] == "photo" => {
                self.take_files(&json!([command["to"]["file"]]), "photo")?;
            }
            Some("add_emoji") => {
                self.take_files(&json!([command["file"]]), "emoji")?;
                let emoji = json!({ "record": "emoji", "id": command["id"],
                    "name": command["name"], "file": command["file"], "by": me,
                    "is_deleted": false });
                self.tell(workspace, &json!([emoji]));
                return None;
            }
            _ => {}
        }
        let company = self.companies.get_mut(&workspace).expect("a workspace");
        let place = |id: &Value| usize::try_from(id.as_u64().expect("an ID") - 1).expect("small");
        let member = &command["member"];
        let changed = match command["command"].as_str() {
            Some("send_message") => {
                let position = company.messages.len() + 1;
                let message = json!({ "record": "message", "id": command["id"],
                    "conversation": GENERAL, "position": position, "author": me, "at": NOW,
                    "files": files,
                    "content": { "type": "text", "body": command["body"], "is_edited": false } });
                company.messages.push(message.clone());
                message
            }
            Some("plan_meeting" | "change_meeting" | "cancel_meeting" | "restore_meeting") => {
                self.obey_about_meeting(workspace, me, command);
                return None;
            }
            Some("create_room" | "rename_room" | "delete_room" | "restore_room") => {
                self.obey_about_room(workspace, command);
                return None;
            }
            Some("set_holiday" | "set_leave_quota") => company.obey_about_leave(workspace, command),
            Some("rename_workspace") => {
                command["name"]
                    .as_str()
                    .expect("a name")
                    .clone_into(&mut company.name);
                workspace_record(workspace, company)
            }
            Some("change_profile") => {
                let mine = &mut company.members[place(&json!(me))];
                let field = &command["to"];
                if field["field"] == "photo" {
                    mine["photo"] = field["file"].clone();
                    let mine = mine.clone();
                    self.tell(workspace, &json!([mine]));
                    return None;
                }
                let key = if field["field"] == "name" {
                    "name"
                } else {
                    "job"
                };
                mine[key] = field["value"].clone();
                mine.clone()
            }
            Some("set_access") => {
                let it = &mut company.members[place(member)];
                it["access"] = command["to"].clone();
                it.clone()
            }
            Some("deactivate_member" | "restore_member") => {
                let it = &mut company.members[place(member)];
                it["is_active"] = json!(command["command"] == "restore_member");
                it.clone()
            }
            _ => return None,
        };
        self.tell(workspace, &json!([changed]));
        None
    }
}

fn epoch(workspace: u64) -> String {
    format!("{workspace:032x}")
}

impl World {
    fn capabilities(&self) -> Value {
        if self.updates.is_some() {
            return updates::capabilities(self.sales.is_some());
        }
        if self.sales.is_some() {
            let all = inupm_protocol::Capability::STEP_3.to_vec();
            return json!([all, sales::capabilities().to_vec()].concat());
        }
        if self.has_leave_rules {
            let all = inupm_protocol::Capability::STEP_3.to_vec();
            return json!([all, inupm_protocol::Capability::STEP_21.to_vec()].concat());
        }
        if self.has_attendance {
            let all = inupm_protocol::Capability::STEP_3.to_vec();
            return json!(
                [
                    all,
                    inupm_protocol::Capability::STEP_15.to_vec(),
                    inupm_protocol::Capability::STEP_20.to_vec()
                ]
                .concat()
            );
        }
        if self.has_apps {
            let all = inupm_protocol::Capability::STEP_3.to_vec();
            return json!([all, inupm_protocol::Capability::STEP_11.to_vec()].concat());
        }
        if self.has_audit {
            let all = inupm_protocol::Capability::STEP_3.to_vec();
            return json!([all, vec![inupm_protocol::Capability::Audit]].concat());
        }
        if self.has_meetings {
            let mut all = inupm_protocol::Capability::STEP_3.to_vec();
            all.push(inupm_protocol::Capability::Meetings);
            all.push(inupm_protocol::Capability::MeetingRooms);
            if self.has_calls {
                all.push(inupm_protocol::Capability::Calls);
            }
            return json!(all);
        }
        if self.has_calls {
            let mut all = inupm_protocol::Capability::STEP_3.to_vec();
            all.push(inupm_protocol::Capability::Calls);
            return json!(all);
        }
        if self.has_files {
            return json!(inupm_protocol::Capability::STEP_3);
        }
        if self.is_talking {
            return json!(inupm_protocol::Capability::STEP_3[..16]);
        }
        json!([
            "messages",
            "channel_members",
            "tasks",
            "members",
            "profile",
            "invitations",
            "workspace_name"
        ])
    }
}

fn workspace_record(id: u64, company: &Company) -> Value {
    let holidays: Vec<_> = company.holidays.values().collect();
    json!({ "record": "workspace", "id": id, "name": company.name, "utc_offset_minutes": 420,
        "holidays": holidays })
}

fn channel_record(company: &Company) -> Value {
    let members: Vec<_> = company.members.iter().map(|it| it["id"].clone()).collect();
    json!({ "record": "conversation", "id": GENERAL, "kind": "channel", "name": "umum",
        "description": "", "members": members, "managers": [1], "posting": "everyone",
        "is_private": false, "is_archived": false })
}

fn snapshot(id: u64, me: u64, company: &Company, is_talking: bool, offers: &Value) -> Value {
    let mut first = vec![workspace_record(id, company)];
    first.extend(company.members.iter().cloned());
    let mut channel = vec![channel_record(company)];
    let mut general = json!({ "scope": "conversation", "id": GENERAL });
    let left_out = if is_talking {
        let count = company.messages.len();
        let left_out = count.saturating_sub(usize::try_from(PAGE).expect("small"));
        general["from"] = json!(left_out + 1);
        channel.push(json!({ "record": "read_mark", "conversation": GENERAL,
            "seen": company.seen }));
        left_out
    } else {
        0
    };
    channel.extend(company.messages.iter().skip(left_out).cloned());
    channel.extend(company.meetings.values().cloned());
    general["records"] = json!(channel);
    json!({ "epoch": epoch(id), "seq": company.seq, "me": me,
        "capabilities": offers,
        "scopes": [{ "scope": "workspace", "records": first }, general] })
}

fn lock(world: &Mutex<World>) -> MutexGuard<'_, World> {
    world.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakeServer {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let address = Address::new(&format!("http://127.0.0.1:{port}")).expect("an address");
        let (world, is_over) = (Arc::<Mutex<World>>::default(), Arc::<AtomicBool>::default());
        let (shared, ends) = (world.clone(), is_over.clone());
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if ends.load(Ordering::Acquire) {
                    return;
                }
                let (world, ends) = (shared.clone(), ends.clone());
                // Whatever goes wrong with one is seen by the application.
                thread::spawn(move || _ = serve(stream, &world, &ends));
            }
        });
        Self {
            address,
            world,
            is_over,
        }
    }

    pub fn world(&self) -> MutexGuard<'_, World> {
        lock(&self.world)
    }

    /// Lets every answer go that was held.
    pub fn release(&self) {
        self.world().held.clear();
    }

    /// Nothing answers any more, or again.
    pub fn set_down(&self, is_down: bool) {
        let mut world = self.world();
        world.is_down = is_down;
        for live in world.lives.drain(..) {
            _ = live.socket.shutdown(Shutdown::Both);
        }
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Release);
        self.set_down(true);
        self.release();
        let address = self
            .address
            .server()
            .trim_start_matches("http://")
            .to_owned();
        // Wakes the thread that waits for the next connection.
        _ = TcpStream::connect(address);
    }
}
