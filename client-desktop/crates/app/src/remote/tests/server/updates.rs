//! A project, and what people said about how it goes.

use inupm_protocol::Capability;
use serde_json::{Value, json};

use super::{Answer, NOW, World, refused};

pub const PROJECT: u64 = 9;
/// Few, so that there is a second page soon.
const PAGE: usize = 2;

#[derive(Default)]
pub struct Log {
    /// The newest last.
    pub said: Vec<Value>,
    gone: Vec<Value>,
}

pub fn capabilities(has_sales: bool) -> Value {
    let mut all = Capability::STEP_3.to_vec();
    all.extend([Capability::Projects, Capability::ProjectFacts]);
    all.extend(Capability::STEP_18);
    if has_sales {
        all.extend(super::sales::capabilities());
    }
    json!(all)
}

pub fn project() -> Value {
    json!({ "scope": "project", "id": PROJECT, "records": [{
        "record": "project", "id": PROJECT, "name": "Gudang", "prefix": "GD",
        "is_private": false, "is_archived": false,
        "stages": [{ "id": 10, "kind": "not_started" }],
    }] })
}

fn take(from: &mut Vec<Value>, id: u64) -> Option<Value> {
    let place = from.iter().position(|it| it["id"] == json!(id))?;
    Some(from.remove(place))
}

impl Log {
    /// Somebody else says how it goes.
    pub fn say(&mut self, id: u64, by: u64, note: &str) {
        self.said.push(json!({
            "id": id, "by": by, "at": NOW + id, "health": "on_track", "note": note,
        }));
    }

    fn page(&self, before: Option<u64>) -> Value {
        let all = self.said.iter().rev();
        let after = all.skip_while(|it| before.is_some_and(|id| it["id"] != json!(id)));
        let older: Vec<_> = after.skip(usize::from(before.is_some())).collect();
        let page = &older[..older.len().min(PAGE)];
        json!({ "updates": page, "has_older": older.len() > PAGE })
    }
}

impl World {
    pub(super) fn answer_updates(&mut self, me: u64, rest: &[&str], body: &Value) -> Answer {
        let Some(log) = &mut self.updates else {
            return refused(404, "unavailable");
        };
        let number = |id: &str| id.parse::<u64>().expect("an ID");
        let mut before = None;
        match rest {
            ["updates"] => {}
            ["updates", id] => {
                let id = number(id);
                _ = take(&mut log.said, id);
                let mut update = body.clone();
                update["id"] = json!(id);
                update["by"] = json!(me);
                update["at"] = json!(NOW);
                log.said.push(update);
            }
            ["updates", id, "delete"] => {
                let found = take(&mut log.said, number(id));
                log.gone.extend(found);
            }
            ["updates", id, "restore"] => {
                let found = take(&mut log.gone, number(id));
                log.said.extend(found);
            }
            [list] => {
                let id = list.strip_prefix("updates?before=").expect("a page");
                before = Some(number(id));
            }
            _ => return refused(404, "unavailable"),
        }
        (200, log.page(before))
    }
}
