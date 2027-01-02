//! Holidays and quotas of leave, without any rule about who sets them.

use serde_json::{Value, json};

use super::{Company, workspace_record};

impl Company {
    /// Returns the record that changed.
    pub(super) fn obey_about_leave(&mut self, workspace: u64, command: &Value) -> Value {
        if command["command"] == "set_leave_quota" {
            let mut members = self.members.iter_mut();
            let member = members.find(|it| it["id"] == command["member"]);
            let member = member.expect("a member");
            member["leave_quota"] = command["days"].clone();
            return member.clone();
        }
        let day = command["day"].as_i64().expect("a day");
        self.holidays.remove(&day);
        if command["name"].is_string() {
            let holiday = json!({ "day": day, "name": command["name"] });
            self.holidays.insert(day, holiday);
        }
        workspace_record(workspace, self)
    }
}
