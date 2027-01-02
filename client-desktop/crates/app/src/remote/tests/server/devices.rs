//! Where accounts are signed in. The ID of a device is its place in the list.

use serde_json::{Value, json};

use super::{Answer, NOW, World, refused};

impl World {
    /// Signs an account in without the application of the test.
    pub fn sign_in_elsewhere(&mut self, email: &str, name: &str) -> u64 {
        self.let_in(email);
        let last = self.devices.last_mut().expect("it was added");
        last.1 = json!({ "system": "windows", "name": name });
        self.devices.len() as u64
    }

    pub(super) fn answer_device(
        &mut self,
        session: &str,
        email: &str,
        rest: &[&str],
        body: &Value,
    ) -> Answer {
        match rest {
            [] => {
                let all = (1_u64..).zip(&self.devices);
                let own =
                    all.filter(|(_, it)| self.sessions.get(&it.0).is_some_and(|it| it == email));
                let own = own.map(|(id, (token, device))| {
                    json!({ "id": id, "since": NOW, "is_this": token == session, "device": device })
                });
                (200, json!({ "devices": own.collect::<Vec<_>>() }))
            }
            ["this"] => {
                let own = self.devices.iter_mut().find(|it| it.0 == session);
                own.expect("it signed in").1 = body.clone();
                (200, json!({}))
            }
            ["end"] => {
                let ix = body["id"]
                    .as_u64()
                    .and_then(|it| usize::try_from(it - 1).ok());
                let token = self.devices[ix.expect("an ID")].0.clone();
                if self.sessions.get(&token).is_none_or(|it| it != email) {
                    return refused(404, "unavailable");
                }
                self.end(&token);
                (200, json!({}))
            }
            _ => refused(404, "unavailable"),
        }
    }
}
