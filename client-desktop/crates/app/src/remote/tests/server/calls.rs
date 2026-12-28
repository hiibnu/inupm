//! Calls, with at most one in each workspace and one more for each meeting. There
//! is no LiveKit behind it.

use inupm_protocol::CallState;
use serde_json::{Value, json};

use super::{Answer, GENERAL, NOW, World, refused};

/// The ID of the first one. The next ones follow it.
pub const CALL: u64 = 700;

#[derive(Clone)]
pub struct Talk {
    workspace: u64,
    id: u64,
    meeting: Option<u64>,
    position: usize,
    by: u64,
    state: CallState,
    people: Vec<u64>,
    /// The latest stay of anyone.
    stay: u64,
}

impl Talk {
    fn record(&self) -> Value {
        let mut call = json!({ "id": self.id, "conversation": GENERAL, "by": self.by,
            "state": self.state, "started": NOW, "people": self.people, "guests": self.people });
        if let Some(meeting) = self.meeting {
            call["meeting"] = json!(meeting);
        }
        if self.state.is_over() {
            call["ended"] = json!(NOW);
        }
        call
    }
}

impl World {
    /// Lets a call be so from now on, as others make it.
    pub fn call(&mut self, workspace: u64, by: u64, state: CallState, people: &[u64]) {
        self.call_at(workspace, None, by, state, people);
    }

    /// The same for the call of a meeting. Returns the ID of the call.
    pub fn call_at(
        &mut self,
        workspace: u64,
        meeting: Option<u64>,
        by: u64,
        state: CallState,
        people: &[u64],
    ) -> u64 {
        let known = self.talks.iter().position(|it| {
            (it.workspace, it.meeting) == (workspace, meeting) && !it.state.is_over()
        });
        let ix = known.unwrap_or_else(|| {
            let count = self.talks.len();
            self.talks.push(Talk {
                workspace,
                id: CALL + count as u64,
                meeting,
                position: self.companies[&workspace].messages.len() + count + 1,
                by,
                state,
                people: Vec::new(),
                stay: 0,
            });
            count
        });
        let talk = &mut self.talks[ix];
        (talk.by, talk.state, talk.people) = (by, state, people.to_vec());
        let (id, position, mut call) = (talk.id, talk.position, talk.record());
        let line = json!({ "record": "message", "id": id, "conversation": GENERAL,
            "position": position, "author": by, "at": NOW,
            "content": { "type": "line", "line": { "line": "call", "call": call } } });
        if state.is_over() {
            let gone = json!([{ "record": "call", "id": id }]);
            self.tell_all(workspace, &json!([line]), &gone);
        } else {
            call["record"] = json!("call");
            self.tell(workspace, &json!([line, call]));
        }
        id
    }

    pub(super) fn answer_call(
        &mut self,
        workspace: u64,
        me: u64,
        what: &str,
        body: &Value,
    ) -> Answer {
        self.asked.push((what.into(), body.clone()));
        let meeting = body["meeting"].as_u64();
        if meeting.is_some_and(|id| !self.has_meeting(workspace, id)) {
            return refused(404, "unavailable");
        }
        let mut talks = self.talks.iter();
        let talk = talks.find(|it| {
            let is_meant = if what == "start" {
                it.meeting == meeting
            } else {
                body["call"] == json!(it.id)
            };
            is_meant && it.workspace == workspace && !it.state.is_over()
        });
        match (what, talk.cloned()) {
            ("start" | "join", talk) if what == "start" || talk.is_some() => {
                let (by, meeting, mut people) = talk.map_or((me, meeting, Vec::new()), |it| {
                    (it.by, it.meeting, it.people)
                });
                people.retain(|it| *it != me);
                people.push(me);
                let id = self.call_at(workspace, meeting, by, CallState::Running, &people);
                self.stays += 1;
                let stay = self.stays;
                let mut talks = self.talks.iter_mut();
                let talk = talks.find(|it| it.id == id).expect("a call");
                talk.stay = stay;
                (
                    200,
                    json!({ "result": "in", "call": talk.record(), "seat": format!("{me}-{stay}"),
                    "url": "ws://127.0.0.1:1", "token": "geheim" }),
                )
            }
            ("leave", Some(talk)) => {
                if body["seat"] == json!(format!("{me}-{}", talk.stay)) {
                    let mut people = talk.people;
                    people.retain(|it| *it != me);
                    let state = if people.is_empty() {
                        CallState::Talked
                    } else {
                        CallState::Running
                    };
                    self.call_at(workspace, talk.meeting, talk.by, state, &people);
                }
                (200, json!({}))
            }
            ("decline", Some(talk)) => {
                self.call_at(workspace, talk.meeting, talk.by, CallState::Declined, &[]);
                (200, json!({}))
            }
            ("leave" | "decline", None) => (200, json!({})),
            _ => refused(404, "unavailable"),
        }
    }
}
