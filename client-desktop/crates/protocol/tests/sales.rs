//! How deals go over the wire, and the one number that both sides could count.

use inupm_protocol::{
    Capability, ContactId, DealId, DealStage, DeleteContact, DeleteDeal, Member, Sales,
    SalesContacts, SaveContact, SaveDeal, SetSalesPerson, WorkspaceId,
    sales::{contact, contact_delete, contacts, deal, deal_delete, sales, sales_people, win_rate},
};
use serde_json::{from_value, json, to_value};

#[test]
fn it_keeps_its_form() {
    let wire = json!({
        "deals": [{
            "id": 9, "client": "PT Maju", "title": "Gudang", "value": 25_000_000,
            "stage": "negotiation", "owner": 2, "contact": "Bu Rina", "project": 7,
            "person": 5, "due": 20_900,
            "since": 1_800_000_000_000_i64,
        }],
        "people": [2],
    });
    let read: Sales = from_value(wire.clone()).expect("it reads");
    assert_eq!(read.deals[0].facts.stage, DealStage::Negotiation);
    assert_eq!(to_value(&read).expect("JSON"), wire);

    let facts = json!({
        "client": "PT Maju", "title": "Gudang", "value": 0, "stage": "lead", "owner": 2,
    });
    for wire in [
        json!({ "to": facts }),
        json!({ "to": facts, "from": facts }),
    ] {
        let read: SaveDeal = from_value(wire.clone()).expect("it reads");
        assert_eq!(to_value(read).expect("JSON"), wire);
    }
    let wire = json!({ "from": facts });
    let read: DeleteDeal = from_value(wire.clone()).expect("it reads");
    assert_eq!(to_value(read).expect("JSON"), wire);
    let wire = json!({ "member": 2, "is_in": true });
    let read: SetSalesPerson = from_value(wire.clone()).expect("it reads");
    assert_eq!(to_value(read).expect("JSON"), wire);

    let later: DealStage = from_value(json!("on_hold")).expect("it is skipped");
    assert_eq!(later, DealStage::Unknown);
    let names = to_value(Capability::STEP_16).expect("JSON");
    assert_eq!(names, json!(["sales"]));
    let names = to_value(Capability::STEP_24).expect("JSON");
    assert_eq!(names, json!(["deal_details"]));
    let names = to_value(Capability::STEP_25).expect("JSON");
    assert_eq!(names, json!(["sales_contacts"]));
}

#[test]
fn a_contact_keeps_its_form() {
    let bare = json!({ "name": "Rina" });
    let whole = json!({ "name": "Rina", "client": "PT Maju", "job": "Pembelian",
        "phone": "0812", "email": "rina@maju.test" });
    for facts in [&bare, &whole] {
        let mut told = facts.clone();
        told["id"] = json!(5);
        let wire = json!({ "contacts": [told] });
        let read: SalesContacts = from_value(wire.clone()).expect("it reads");
        assert_eq!(to_value(&read).expect("JSON"), wire);
        let wire = json!({ "to": facts, "from": bare });
        let read: SaveContact = from_value(wire.clone()).expect("it reads");
        assert_eq!(to_value(read).expect("JSON"), wire);
        let wire = json!({ "from": facts });
        let read: DeleteContact = from_value(wire.clone()).expect("it reads");
        assert_eq!(to_value(read).expect("JSON"), wire);
    }
}

#[test]
fn who_sees_them_is_said_only_where_it_is_so() {
    let mut wire = json!({
        "id": 2, "name": "Dewi", "job": "", "access": "member", "is_active": true,
    });
    let read: Member = from_value(wire.clone()).expect("it reads");
    assert!(!read.profile.sees_sales);
    let told = to_value(&read).expect("JSON");
    assert!(told.get("sees_sales").is_none(), "{told}");
    wire["sees_sales"] = json!(true);
    let read: Member = from_value(wire).expect("it reads");
    assert!(read.profile.sees_sales);
}

#[test]
fn it_has_addresses_of_its_own() {
    let workspace = WorkspaceId::new(7).expect("an ID");
    let id = DealId::new(9).expect("an ID");
    assert_eq!(sales(workspace), "/v1/workspaces/7/sales");
    assert_eq!(deal(workspace, id), "/v1/workspaces/7/sales/deals/9");
    assert_eq!(
        deal_delete(workspace, id),
        "/v1/workspaces/7/sales/deals/9/delete"
    );
    assert_eq!(sales_people(workspace), "/v1/workspaces/7/sales/people");
    let id = ContactId::new(5).expect("an ID");
    assert_eq!(contacts(workspace), "/v1/workspaces/7/sales/contacts");
    assert_eq!(contact(workspace, id), "/v1/workspaces/7/sales/contacts/5");
    assert_eq!(
        contact_delete(workspace, id),
        "/v1/workspaces/7/sales/contacts/5/delete"
    );
}

#[test]
fn only_what_was_decided_counts_for_the_rate() {
    assert_eq!(win_rate(0, 0), None);
    assert_eq!(win_rate(0, 3), Some(0));
    assert_eq!(win_rate(3, 0), Some(100));
    assert_eq!(win_rate(1, 2), Some(33));
    assert_eq!(win_rate(2, 1), Some(67));
    let open: Vec<_> = DealStage::ALL
        .into_iter()
        .filter(|it| it.is_open())
        .collect();
    assert_eq!(
        open,
        [DealStage::Lead, DealStage::Proposal, DealStage::Negotiation]
    );
}
