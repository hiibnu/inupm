//! How the log of a project goes over the wire.

use inupm_protocol::{
    Capability, GoalStatus, ProjectId, ProjectUpdateId, ProjectUpdates, SayUpdate, WorkspaceId,
    updates::{update, update_delete, update_restore, updates},
};
use serde_json::{from_value, json, to_value};

#[test]
fn it_keeps_its_form() {
    let mut wire = json!({ "updates": [{
        "id": 9, "by": 2, "at": 1_800_000_000_000_i64, "health": "at_risk",
        "note": "Rak terlambat",
    }] });
    let read: ProjectUpdates = from_value(wire.clone()).expect("it reads");
    assert!(!read.has_older);
    assert_eq!(to_value(&read).expect("JSON"), wire);
    wire["has_older"] = json!(true);
    let read: ProjectUpdates = from_value(wire.clone()).expect("it reads");
    assert_eq!(to_value(&read).expect("JSON"), wire);

    let wire = json!({ "health": "behind", "note": "Rak terlambat" });
    let read: SayUpdate = from_value(wire.clone()).expect("it reads");
    assert_eq!(read.health, GoalStatus::Behind);
    assert_eq!(to_value(read).expect("JSON"), wire);
    let names = to_value(Capability::STEP_18).expect("JSON");
    assert_eq!(names, json!(["project_updates"]));
}

#[test]
fn it_has_addresses_of_its_own() {
    let workspace = WorkspaceId::new(7).expect("an ID");
    let project = ProjectId::new(8).expect("an ID");
    let id = ProjectUpdateId::new(9).expect("an ID");
    let all = "/v1/workspaces/7/projects/8/updates";
    assert_eq!(updates(workspace, project, None), all);
    assert_eq!(
        updates(workspace, project, Some(id)),
        format!("{all}?before=9")
    );
    assert_eq!(update(workspace, project, id), format!("{all}/9"));
    assert_eq!(
        update_delete(workspace, project, id),
        format!("{all}/9/delete")
    );
    assert_eq!(
        update_restore(workspace, project, id),
        format!("{all}/9/restore")
    );
}
