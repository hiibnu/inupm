//! Checking in and out. Every mark is at the same moment, an hour and a half
//! before whoever asks.

use serde_json::{Value, json};

use super::{Answer, NOW, World, refused};

/// The day of `NOW` in the workspaces here.
pub const TODAY: i32 = 20_813;

impl World {
    /// Notes what somebody did on a day, in milliseconds.
    pub fn note_work(&mut self, whose: (u64, u64), day: i32, at: u64, state: &str) {
        let days = self.attended.entry(whose).or_default();
        let marks = days.entry(day).or_default();
        marks.push(json!({ "at": at, "state": state }));
    }

    pub(super) fn answer_attendance(
        &mut self,
        workspace: u64,
        me: u64,
        rest: &[&str],
        body: &Value,
    ) -> Answer {
        let now = NOW + 90 * 60_000;
        let of_me = usize::try_from(me - 1).expect("small");
        let access = &self.companies[&workspace].members[of_me]["access"];
        match rest {
            ["today"] if matches!(access.as_str(), Some("owner" | "admin")) => {
                let own = self.attended.iter().filter(|it| it.0.0 == workspace);
                let people = own.filter_map(|((_, member), days)| {
                    let marks = days.get(&TODAY)?;
                    Some(json!({ "member": member, "marks": marks }))
                });
                let people: Vec<_> = people.collect();
                (200, json!({ "now": now, "people": people }))
            }
            [] if access != "guest" => {
                if let Some(state) = body["to"].as_str() {
                    self.note_work((workspace, me), TODAY, NOW, state);
                }
                let days = self.attended.get(&(workspace, me));
                let days = days.into_iter().flatten().rev();
                let days: Vec<_> = days
                    .map(|(day, marks)| json!({ "day": day, "marks": marks }))
                    .collect();
                (200, json!({ "now": now, "today": TODAY, "days": days }))
            }
            [first, last] if access != "guest" => {
                let [first, last] = [first, last].map(|it| it.parse::<i32>().expect("a day"));
                let days = self.attended.get(&(workspace, me)).into_iter().flatten();
                let days = days.filter(|(day, _)| (first..=last).contains(*day)).rev();
                let days = days.map(|(day, marks)| json!({ "day": day, "marks": marks }));
                let days: Vec<_> = days.collect();
                (200, json!({ "now": now, "today": TODAY, "days": days }))
            }
            _ => refused(404, "unavailable"),
        }
    }
}
