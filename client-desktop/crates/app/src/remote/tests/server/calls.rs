//! Calls, with at most one in each workspace. There is no LiveKit behind it.

use inupm_protocol::CallState;
use serde_json::{Value, json};

use super::{Answer, GENERAL, NOW, World, refused};

/// The ID of the first one. The next ones follow it.
pub const CALL: u64 = 700;

/// The call of a workspace.
#[derive(Clone)]
pub struct Talk {
    id: u64,
    by: u64,
    state: CallState,
    people: Vec<u64>,
    /// The latest stay of anyone.
    stay: u64,
}

impl World {
    /// Lets a call be so from now on, as others make it.
    pub fn call(&mut self, workspace: u64, by: u64, state: CallState, people: &[u64]) {
        let known = self.talks.get(&workspace);
        let id = known.map_or(CALL, |it| it.id + u64::from(it.state.is_over()));
        let stay = known.map_or(0, |it| it.stay);
        let talk = Talk {
            id,
            by,
            state,
            people: people.to_vec(),
            stay,
        };
        let mut call = json!({ "id": id, "conversation": GENERAL, "by": by, "state": state,
            "started": NOW, "people": people, "guests": people });
        if state.is_over() {
            call["ended"] = json!(NOW);
        }
        self.talks.insert(workspace, talk);
        let line = json!({ "record": "message", "id": id, "conversation": GENERAL,
            "position": id - CALL + 1, "author": by, "at": NOW,
            "content": { "type": "line", "line": { "line": "call", "call": call } } });
        if state.is_over() {
            let gone = json!([{ "record": "call", "id": id }]);
            self.tell_all(workspace, &json!([line]), &gone);
        } else {
            call["record"] = json!("call");
            self.tell(workspace, &json!([line, call]));
        }
    }

    pub(super) fn answer_call(
        &mut self,
        workspace: u64,
        me: u64,
        what: &str,
        body: &Value,
    ) -> Answer {
        self.asked.push((what.into(), body.clone()));
        let talk = self.talks.get(&workspace).cloned();
        let talk = talk.filter(|it| !it.state.is_over());
        match (what, talk) {
            ("start" | "join", talk) if what == "start" || talk.is_some() => {
                let (by, mut people) = talk.map_or((me, Vec::new()), |it| (it.by, it.people));
                people.retain(|it| *it != me);
                people.push(me);
                self.call(workspace, by, CallState::Running, &people);
                let talk = self.talks.get_mut(&workspace).expect("a call");
                talk.stay += 1;
                let seat = format!("{me}-{}", talk.stay);
                let call = json!({ "id": talk.id, "conversation": GENERAL, "by": by,
                    "state": "running", "started": NOW, "people": people });
                (
                    200,
                    json!({ "result": "in", "call": call, "seat": seat,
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
                    self.call(workspace, talk.by, state, &people);
                }
                (200, json!({}))
            }
            ("decline", Some(talk)) => {
                self.call(workspace, talk.by, CallState::Declined, &[]);
                (200, json!({}))
            }
            ("leave" | "decline", None) => (200, json!({})),
            _ => refused(404, "unavailable"),
        }
    }
}
