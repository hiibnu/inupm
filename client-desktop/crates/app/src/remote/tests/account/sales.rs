//! Deals and contacts, which only managers and whom they chose see.

use inupm_ui::decimal_mark;

use super::*;
use crate::remote::tests::server::updates::PROJECT;
use crate::switcher::{Choice, Command};

const SALES: &str = "/v1/workspaces/2147483655/sales";
const CLIENT: &str = "PT Maju Rahasia";

async fn sit_down<'a>(
    cx: &'a mut TestAppContext,
    folder: &Folder,
    server: &FakeServer,
    who: &str,
) -> Run<'a> {
    offices(&mut server.world());
    _ = server.world().sales.get_or_insert_default();
    let mut run = Run::open(cx, folder, server).await;
    if who == RANI {
        run.choose(RANI, RAKIT);
    } else {
        run.prove(who);
        if run.is_shown(("open-workspace", RAKIT)) {
            run.enter(RAKIT);
        }
        run.arrive(RAKIT);
    }
    run.live();
    run
}

impl Run<'_> {
    fn open_sales(&mut self) {
        let shell = self.shell.clone();
        self.act(|window, cx| shell.update(cx, |shell, cx| shell.open_sales(window, cx)));
        self.settle();
    }

    fn offers_sales(&mut self) -> bool {
        let shell = self.shell.clone();
        self.act(|window, cx| shell.update(cx, |shell, cx| shell.open_switcher(window, cx)));
        self.act(|window, cx| window.input(&text("sales.title"), cx));
        self.settle();
        let switcher = shell.read_with(self.cx, |shell, _| shell.switcher());
        let has = switcher.expect("it is open").read_with(self.cx, |it, _| {
            it.choices()
                .any(|it| matches!(it, Choice::Run(Command::Sales)))
        });
        // The first one empties the field.
        self.press("escape");
        self.press("escape");
        has
    }

    /// Fills the form in, which begins with the client.
    fn describe(&mut self, client: &str, work: &str, value: &str) {
        self.write(client);
        self.press("tab");
        self.write(work);
        self.press("tab");
        self.write(value);
    }

    /// Opens a menu of a row and takes the item at this position.
    fn pick(&mut self, menu: &'static str, deal: u64, position: usize) {
        self.click((menu, deal));
        for _ in 0..position {
            self.press("down");
        }
        self.press("enter");
    }

    fn has_form(&mut self) -> bool {
        // One that is closing is still drawn.
        self.act(WindowExt::has_active_dialog)
    }
}

#[gpui_kit::test]
async fn a_deal_goes_from_its_first_note_to_won(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("sales"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server, RANI).await;
    run.open_sales();
    run.until("an empty list", |run| run.is_shown("no-deals"));
    assert!(run.label("sales-rate").ends_with('–'));

    run.click("new-deal");
    run.click("confirm-form");
    assert_eq!(run.label("deal-lack"), *text("sales.client_missing"));
    let half = format!("1{}5", decimal_mark());
    run.describe(CLIENT, "Gudang", &half);
    run.click("confirm-form");
    assert_eq!(run.label("deal-lack"), *text("sales.value_wrong"));
    assert!(server.world().deal(RAKIT).is_none());
    // The keyboard is where something is wrong.
    run.write("25000000");
    run.click("confirm-form");
    run.until("the row", |run| {
        !run.has_form() && !run.is_shown("no-deals")
    });
    let (id, facts) = server.world().deal(RAKIT).expect("a deal");
    let wanted = json!({ "client": CLIENT, "title": "Gudang", "value": 25_000_000,
        "stage": "lead", "owner": 1 });
    assert_eq!(facts, wanted);
    let row = run.label(("deal", id));
    assert!(row.contains(CLIENT) && row.contains(&*text("sales.lead")));
    assert!(run.label("sales-count").ends_with(": 1"));

    // The fourth stage.
    run.pick("deal-stage", id, 4);
    run.until("it is won", |run| run.label("sales-rate").ends_with("100%"));
    assert!(run.label("sales-count").ends_with(": 0"));

    // A stage lists only its own deals.
    run.click(("sales-stage", 0_usize));
    assert!(run.is_shown("no-deals") && !run.is_shown(("deal", id)));
    run.click(("sales-stage", 3_usize));
    assert!(run.is_shown(("deal", id)));
    run.click(("sales-stage", 3_usize));

    run.pick("deal-menu", id, 2);
    run.until("it is gone", |run| !run.is_shown(("deal", id)));
    assert!(server.world().deal(RAKIT).is_none());
    run.click("undo-deal");
    run.until("it is back", |run| run.is_shown(("deal", id)));
    assert_eq!(server.world().deal(RAKIT).expect("it").1["stage"], "won");

    // The server did it, and only its answer got lost. Then the undo fails.
    let path = format!("POST {SALES}/deals/{id}");
    let failed = json!({ "error": "failed" });
    server
        .world()
        .plan(&format!("{path}/delete"), 500, failed.clone());
    run.pick("deal-menu", id, 2);
    run.until("the doubt", |run| {
        run.label("notice") == *text("sales.unsure")
    });
    server.world().sales.as_mut().expect("it").deals.clear();
    server.world().plan(&path, 500, failed);
    run.click("undo-deal");
    run.linger();
    assert!(server.world().deal(RAKIT).is_none());
    run.click("undo-deal");
    run.until("it is back again", |run| run.is_shown(("deal", id)));
    assert_eq!(server.world().deal(RAKIT).expect("it").1["stage"], "won");

    // None of it is on the disk.
    run.pass(Duration::from_secs(2));
    assert!(!folder.holding(&["Rakit"]).is_empty(), "there are files");
    assert_eq!(folder.holding(&[CLIENT]), [] as [PathBuf; 0]);
    run.sign_out();
    run.until("nobody is in", Run::is_out);
    assert!(run.remote(|remote, _| remote.sales(company(RAKIT)).is_none()));
}

#[gpui_kit::test]
async fn a_deal_is_found_by_its_contact_and_leads_to_its_project(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("sales-details"), FakeServer::start());
    _ = server.world().updates.get_or_insert_default();
    let mut run = sit_down(cx, &folder, &server, RANI).await;
    run.open_sales();
    run.until("an empty list", |run| run.is_shown("no-deals"));
    run.click("new-deal");
    run.describe(CLIENT, "Rak", "1");
    run.press("tab");
    run.write("Bu Rina");
    assert!(run.is_shown("deal-newcomer"));
    run.click("deal-form-project");
    // No project comes first.
    run.press("down");
    run.press("down");
    run.press("enter");
    run.click("confirm-form");
    run.until("the row", |run| !run.has_form());
    let (id, facts) = server.world().deal(RAKIT).expect("a deal");
    let (person, contact) = server.world().contact(RAKIT).expect("a contact");
    assert_eq!(facts["person"], json!(person));
    assert_eq!(contact, json!({ "name": "Bu Rina", "client": CLIENT }));
    assert_eq!(facts["project"], json!(PROJECT));
    assert!(run.label(("deal", id)).contains("Gudang"));

    for (words, is_there) in [("rina", true), ("gudang maju", true), ("budi", false)] {
        run.click("sales-search");
        run.write(words);
        assert_eq!(run.is_shown(("deal", id)), is_there, "{words}");
    }
    assert_eq!(run.label("no-deals"), *text("sales.none_found"));
    run.press(cmd!("a"));
    run.press("backspace");
    run.pick("deal-menu", id, 2);
    assert!(!run.is_shown("sales-page"));
}

#[gpui_kit::test]
async fn a_contact_is_chosen_changed_and_brought_back(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("sales-contacts"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server, RANI).await;
    run.open_sales();
    run.until("an empty list", |run| run.is_shown("no-deals"));
    run.click("sales-contacts");
    run.until("no contacts", |run| run.is_shown("no-contacts"));
    run.click("new-deal");
    run.click("confirm-form");
    assert_eq!(
        run.label("contact-lack"),
        *text("sales.contact_name_missing")
    );
    run.write("Bu Rina");
    run.press("tab");
    run.write(CLIENT);
    run.click("confirm-form");
    run.until("the row", |run| {
        !run.has_form() && !run.is_shown("no-contacts")
    });
    let (id, first) = server.world().contact(RAKIT).expect("a contact");

    // Whoever works for the client is offered before anything is typed.
    run.click("sales-deals");
    run.click("new-deal");
    run.describe(CLIENT, "Rak", "1");
    run.click(("pick-contact", id));
    assert!(!run.is_shown("deal-newcomer"));
    run.click("confirm-form");
    run.until("the deal", |run| !run.has_form());
    let (deal, facts) = server.world().deal(RAKIT).expect("a deal");
    assert_eq!(facts["person"], json!(id));
    assert!(run.label(("deal", deal)).contains("Bu Rina"));
    run.click("sales-contacts");
    assert!(
        run.label(("contact", id))
            .contains(&*text("sales.one_deal"))
    );

    run.pick("contact-menu", id, 1);
    for _ in 0..3 {
        run.press("tab");
    }
    run.write("0812");
    run.click("confirm-form");
    run.until("the number", |run| {
        !run.has_form() && run.label(("contact", id)).contains("0812")
    });
    let (_, changed) = server.world().contact(RAKIT).expect("it");
    assert_eq!(changed["phone"], "0812");
    assert_eq!(changed["client"], first["client"]);

    // Changing and copying the number come first.
    run.pick("contact-menu", id, 3);
    run.until("it is gone", |run| !run.is_shown(("contact", id)));
    assert!(server.world().contact(RAKIT).is_none());
    run.click("undo-contact");
    run.until("it is back", |run| run.is_shown(("contact", id)));
    assert_eq!(server.world().contact(RAKIT).expect("it").1, changed);

    run.pass(Duration::from_secs(2));
    assert_eq!(folder.holding(&["Bu Rina"]), [] as [PathBuf; 0]);
}

#[gpui_kit::test]
async fn the_nearest_day_comes_first(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("sales-days"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server, RANI).await;
    let today = i32::try_from(run.data(|data| data.now().day())).expect("small");
    let today = today + inupm_protocol::Day::FIRST_IN_APP.get();
    for (id, stage, due) in [
        (1, "lead", None),
        (2, "won", Some(today - 9)),
        (3, "lead", Some(today + 5)),
        (4, "lead", Some(today - 1)),
    ] {
        let mut facts = json!({ "client": CLIENT, "title": "Rak", "value": 1, "stage": stage,
            "owner": 1 });
        if let Some(due) = due {
            facts["due"] = json!(due);
        }
        let mut world = server.world();
        let book = world.sales.as_mut().expect("it has them");
        book.deals.insert((RAKIT, id), facts);
    }
    run.open_sales();
    run.until("the list", |run| run.is_shown(("deal", 4_u64)));
    let yesterday = text_with("sales.late", "date", &text("date.yesterday"));
    assert!(run.label(("deal", 4_u64)).contains(&*yesterday));
    let late = text_with("sales.late", "date", "");
    assert!(!run.label(("deal", 2_u64)).contains(&*late), "it is won");

    run.click("sales-order");
    run.press("down");
    run.press("down");
    run.press("enter");
    let tops =
        [4_u64, 3, 1, 2].map(|id| run.act(|window, _| window.find(("deal", id)).bounds().top()));
    assert!(tops.is_sorted(), "{tops:?}");

    // What somebody does not touch stays as it is.
    run.pick("deal-menu", 3, 1);
    run.click("confirm-form");
    run.until("the form goes", |run| !run.has_form());
    let world = server.world();
    let facts = &world.sales.as_ref().expect("it has them").deals[&(RAKIT, 3)];
    assert_eq!(facts["due"], json!(today + 5));
}

#[gpui_kit::test]
async fn a_member_sees_them_while_chosen(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("sales-member"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server, DEWI).await;
    run.open_sales();
    assert!(!run.is_shown("sales-page") && !run.offers_sales());

    server.world().set_seller(RAKIT, 2, true);
    run.until("she is chosen", |run| run.data(Workspace::sees_sales));
    assert!(run.offers_sales());
    run.open_sales();
    run.until("the list", |run| run.is_shown("no-deals"));
    assert!(run.is_shown("new-deal") && !run.is_shown("sales-people"));

    // It closes under her, and what she saw is gone.
    server.world().set_seller(RAKIT, 2, false);
    run.until("the page goes", |run| !run.is_shown("sales-page"));
    assert!(run.remote(|remote, _| remote.sales(company(RAKIT)).is_none()));
    assert!(!run.offers_sales());

    // A guest does not, whatever was chosen before.
    let guest = json!({ "command": "set_access", "member": 2, "to": "guest" });
    _ = server.world().obey(RAKIT, 1, &guest);
    server.world().set_seller(RAKIT, 2, true);
    run.until("she is a guest", |run| {
        run.data(|data| data.access() == Access::Guest)
    });
    run.linger();
    assert!(!run.data(Workspace::sees_sales));
}

#[gpui_kit::test]
async fn managers_choose_who_sees_them(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("sales-people"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server, RANI).await;
    run.open_sales();
    run.until("the list", |run| run.is_shown("no-deals"));
    for is_in in [true, false] {
        run.click("sales-people");
        assert!(!run.is_shown(("person", 1_u64)), "she sees them anyway");
        run.click(("person", 2_u64));
        run.click("confirm-form");
        run.until("the dialog goes", |run| !run.has_form());
        assert_eq!(server.world().is_seller(RAKIT, 2), is_in);
    }

    // The server did it, and only its answer got lost. Changing one's mind is
    // still a change.
    run.click("sales-people");
    run.click(("person", 2_u64));
    let failed = json!({ "error": "failed" });
    server
        .world()
        .plan(&format!("POST {SALES}/people"), 500, failed);
    run.click("confirm-form");
    run.until("the doubt", |run| {
        run.label("sales-people-problem") == *text("sales.unsure")
    });
    server.world().set_seller(RAKIT, 2, true);
    run.click(("person", 2_u64));
    run.click("confirm-form");
    run.until("the dialog goes", |run| !run.has_form());
    assert!(!server.world().is_seller(RAKIT, 2));
}

#[gpui_kit::test]
async fn whatever_keeps_a_deal_back_is_said(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("sales-failures"), FakeServer::start());
    let failed = json!({ "error": "failed" });
    server
        .world()
        .plan(&format!("GET {SALES}"), 500, failed.clone());
    let mut run = sit_down(cx, &folder, &server, RANI).await;
    run.open_sales();
    run.until("the reason", |run| {
        run.label("sales-problem") == *text("sales.failing")
    });
    assert!(!run.is_shown("new-deal"));
    run.click("sales-again");
    run.until("the list", |run| run.is_shown("no-deals"));
    assert!(!run.is_shown("sales-problem"));

    run.click("new-deal");
    run.describe(CLIENT, "Gudang", "1");
    server.set_down(true);
    run.click("confirm-form");
    run.until("the doubt", |run| {
        run.label("deal-problem") == *text("sales.unsure")
    });
    assert!(run.has_form(), "what was typed stays");
    server.set_down(false);
    run.live();
    run.click("confirm-form");
    run.until("it is there", |run| !run.has_form());

    // Somebody else was faster, and the page shows what they did.
    let (id, _) = server.world().deal(RAKIT).expect("one deal");
    // The page just looked, so it does not look again before the click.
    run.pass(Duration::from_secs(31));
    run.linger();
    let changed = {
        let mut world = server.world();
        let book = world.sales.as_mut().expect("it has them");
        let facts = book.deals.get_mut(&(RAKIT, id)).expect("the deal");
        facts["stage"] = json!("lost");
        text("sales.lost")
    };
    run.pick("deal-stage", id, 4);
    run.until("theirs", |run| run.label(("deal", id)).contains(&*changed));
    assert_eq!(run.label("notice"), *text("sales.changed"));
}

#[gpui_kit::test]
async fn a_server_without_them_has_no_page(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("sales-none"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    run.open_sales();
    assert!(!run.is_shown("sales-page") && !run.offers_sales());
    assert_eq!(server.world().count(&format!("GET {SALES}")), 0);
}
