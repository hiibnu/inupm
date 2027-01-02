//! Deals and contacts, in the order in which they were written down.

use std::collections::BTreeMap;

use inupm_protocol::Capability;
use serde_json::{Value, json};

use super::{Answer, NOW, World, refused};

#[derive(Default)]
pub struct Book {
    /// What people said about each, by workspace and deal.
    pub deals: BTreeMap<(u64, u64), Value>,
    /// In the same way.
    pub contacts: BTreeMap<(u64, u64), Value>,
}

pub fn capabilities() -> [Capability; 3] {
    [
        Capability::Sales,
        Capability::DealDetails,
        Capability::SalesContacts,
    ]
}

/// Writes one down or takes it away, if nobody was faster.
fn change(
    all: &mut BTreeMap<(u64, u64), Value>,
    key: (u64, u64),
    body: &Value,
) -> Result<(), Answer> {
    let known = all.get(&key).cloned().unwrap_or_default();
    if known != body["to"] && known != body["from"] {
        return Err(refused(409, "changed"));
    }
    if body["to"].is_null() {
        all.remove(&key);
    } else {
        all.insert(key, body["to"].clone());
    }
    Ok(())
}

impl World {
    /// Lets a member see them, or no longer.
    pub fn set_seller(&mut self, workspace: u64, member: u64, is_in: bool) {
        let company = self.companies.get_mut(&workspace).expect("a workspace");
        let it = &mut company.members[usize::try_from(member - 1).expect("small")];
        it["sees_sales"] = json!(is_in);
        let changed = json!([it.clone()]);
        self.tell(workspace, &changed);
    }

    pub fn is_seller(&self, workspace: u64, member: u64) -> bool {
        let nth = usize::try_from(member - 1).expect("small");
        self.companies[&workspace].members[nth]["sees_sales"] == true
    }

    /// The only deal of a workspace.
    pub fn deal(&self, workspace: u64) -> Option<(u64, Value)> {
        let book = self.sales.as_ref().expect("it has them");
        let mut all = book.deals.iter().filter(|it| it.0.0 == workspace);
        let only = all.next().map(|(key, facts)| (key.1, facts.clone()));
        assert!(all.next().is_none(), "there is a second one");
        only
    }

    /// The only contact of a workspace.
    pub fn contact(&self, workspace: u64) -> Option<(u64, Value)> {
        let book = self.sales.as_ref().expect("it has them");
        let mut all = book.contacts.iter().filter(|it| it.0.0 == workspace);
        let only = all.next().map(|(key, facts)| (key.1, facts.clone()));
        assert!(all.next().is_none(), "there is a second one");
        only
    }

    pub(super) fn answer_sales(
        &mut self,
        workspace: u64,
        me: u64,
        rest: &[&str],
        body: &Value,
    ) -> Answer {
        let nth = usize::try_from(me - 1).expect("small");
        let access = self.companies[&workspace].members[nth]["access"].clone();
        let is_manager = access == "owner" || access == "admin";
        let is_chosen = self.is_seller(workspace, me) && access != "guest";
        let Some(book) = self.sales.as_mut().filter(|_| is_manager || is_chosen) else {
            return refused(404, "unavailable");
        };
        match rest {
            [] => {}
            ["deals", id] | ["deals", id, "delete"] => {
                let key = (workspace, id.parse().expect("an ID"));
                if let Err(refused) = change(&mut book.deals, key, body) {
                    return refused;
                }
            }
            ["contacts", rest @ ..] => {
                if let [id, ..] = rest {
                    let key = (workspace, id.parse().expect("an ID"));
                    if let Err(refused) = change(&mut book.contacts, key, body) {
                        return refused;
                    }
                }
                let contacts = book.contacts.iter().filter(|it| it.0.0 == workspace);
                let contacts = contacts.map(|((_, id), facts)| {
                    let mut contact = facts.clone();
                    contact["id"] = json!(id);
                    contact
                });
                let contacts: Vec<_> = contacts.collect();
                return (200, json!({ "contacts": contacts }));
            }
            ["people"] if is_manager => {
                let member = body["member"].as_u64().expect("a member");
                self.set_seller(workspace, member, body["is_in"] == true);
            }
            _ => return refused(404, "unavailable"),
        }
        let book = self.sales.as_ref().expect("it has them");
        let deals = book.deals.iter().filter(|it| it.0.0 == workspace);
        let deals = deals.map(|((_, id), facts)| {
            let mut deal = facts.clone();
            deal["id"] = json!(id);
            deal["since"] = json!(NOW);
            deal
        });
        let deals: Vec<_> = deals.collect();
        let members = self.companies[&workspace].members.iter();
        let people = members.filter(|it| it["sees_sales"] == true);
        let people: Vec<_> = people.map(|it| it["id"].clone()).collect();
        (200, json!({ "deals": deals, "people": people }))
    }
}
