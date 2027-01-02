//! Planned meetings of the channel, without any rule about who and when.

use serde_json::{Value, json};

use super::{GENERAL, NOW, World};

impl World {
    /// Lets a meeting be so from now on. `plan` holds its title, time, length,
    /// and people.
    pub fn meet(&mut self, workspace: u64, id: u64, by: u64, plan: &Value) {
        let mut meeting = json!({ "id": id, "conversation": GENERAL, "by": by });
        for key in [
            "title",
            "at",
            "minutes",
            "people",
            "note",
            "room",
            "is_cancelled",
        ] {
            if !plan[key].is_null() {
                meeting[key] = plan[key].clone();
            }
        }
        let company = self.companies.get_mut(&workspace).expect("a workspace");
        let known = company.messages.iter().position(|it| it["id"] == json!(id));
        let ix = known.unwrap_or(company.messages.len());
        let line = json!({ "record": "message", "id": id, "conversation": GENERAL,
            "position": ix + 1, "author": by, "at": NOW,
            "content": { "type": "line", "line": { "line": "meeting", "meeting": meeting } } });
        if known.is_some() {
            company.messages[ix] = line.clone();
        } else {
            company.messages.push(line.clone());
        }
        if meeting["is_cancelled"] == json!(true) {
            company.meetings.remove(&id);
            let gone = json!([{ "record": "meeting", "id": id }]);
            self.tell_all(workspace, &json!([line]), &gone);
        } else {
            meeting["record"] = json!("meeting");
            company.meetings.insert(id, meeting.clone());
            self.tell(workspace, &json!([line, meeting]));
        }
    }

    pub(super) fn obey_about_meeting(&mut self, workspace: u64, me: u64, command: &Value) {
        let what = command["command"].as_str().expect("a command");
        if what == "plan_meeting" {
            let id = command["id"].as_u64().expect("an ID");
            self.meet(workspace, id, me, command);
            return;
        }
        let id = command["meeting"].as_u64().expect("an ID");
        let mut lines = self.companies[&workspace].messages.iter();
        let line = lines.find(|it| it["id"] == json!(id)).expect("a meeting");
        let mut plan = line["content"]["line"]["meeting"].clone();
        let by = plan["by"].as_u64().expect("a member");
        if what == "change_meeting" {
            plan = command.clone();
        }
        plan["is_cancelled"] = json!(what == "cancel_meeting");
        self.meet(workspace, id, by, &plan);
    }

    /// Nothing else is kept of a room, so only its first connection hears of it.
    pub(super) fn obey_about_room(&mut self, workspace: u64, command: &Value) {
        let mut id = [&command["id"], &command["room"]].into_iter();
        let id = id.find(|it| it.is_u64()).expect("an ID").clone();
        if command["command"] == "delete_room" {
            let gone = json!([{ "record": "meeting_room", "id": id }]);
            self.tell_all(workspace, &json!([]), &gone);
        } else {
            let name = command["name"].as_str().unwrap_or("Aula");
            let room = json!({ "record": "meeting_room", "id": id, "name": name });
            self.tell(workspace, &json!([room]));
        }
    }

    pub(super) fn has_meeting(&self, workspace: u64, id: u64) -> bool {
        self.companies[&workspace].meetings.contains_key(&id)
    }
}
