//! Deals and contacts: who sees them, and how they change. Section 115 of
//! `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{
    copy::Copy,
    device::{MALFORMED, NOT_THERE, Refusal, SIGNED_OUT},
    goals::gives,
    *,
};
use inupm_protocol::{
    Access, AuditPage, Audited, Command, ContactFacts, ContactId, Day, DealFacts, DealId,
    DealStage, DeleteContact, DeleteDeal, ErrorCode, MemberId, ProjectField, ProjectId, Record,
    RecordKey, Sales, SalesContacts, SaveContact, SaveDeal, SetSalesPerson,
    audit::audit,
    limits,
    sales::{contact, contact_delete, contacts, deal, deal_delete, sales, sales_people},
};
use inupm_server::{MIGRATOR, dev_seed};
use sqlx::{Executor, PgPool, migrate::Migrator};

const CHANGED: Refusal = (409, ErrorCode::Changed);
const FULL: Refusal = (507, ErrorCode::OverQuota);
const DEALS: &str = "SELECT count(*) FROM deals";

fn facts(owner: MemberId) -> DealFacts {
    DealFacts {
        client: "PT Maju".to_owned(),
        title: "Gudang baru".to_owned(),
        value: 25_000_000,
        stage: DealStage::Lead,
        owner,
        contact: String::new(),
        project: None,
        person: None,
        due: None,
    }
}

fn rina() -> ContactFacts {
    ContactFacts {
        name: "Rina".to_owned(),
        client: "PT Maju".to_owned(),
        job: "Pembelian".to_owned(),
        phone: "0812 000".to_owned(),
        email: "rina@maju.test".to_owned(),
    }
}

async fn known(person: &Person) -> Result<SalesContacts, Refusal> {
    person.device().get(&contacts(person.workspace)).await
}

async fn note(
    person: &Person,
    id: ContactId,
    to: &ContactFacts,
    from: Option<&ContactFacts>,
) -> Result<SalesContacts, Refusal> {
    let wanted = SaveContact {
        to: to.clone(),
        from: from.cloned(),
    };
    let path = contact(person.workspace, id);
    person.device().post(&path, &wanted).await
}

async fn forget(
    person: &Person,
    id: ContactId,
    from: &ContactFacts,
) -> Result<SalesContacts, Refusal> {
    let path = contact_delete(person.workspace, id);
    let wanted = DeleteContact { from: from.clone() };
    person.device().post(&path, &wanted).await
}

async fn list(person: &Person) -> Result<Sales, Refusal> {
    person.device().get(&sales(person.workspace)).await
}

async fn save(
    person: &Person,
    id: DealId,
    to: &DealFacts,
    from: Option<&DealFacts>,
) -> Result<Sales, Refusal> {
    let wanted = SaveDeal {
        to: to.clone(),
        from: from.cloned(),
    };
    let path = deal(person.workspace, id);
    person.device().post(&path, &wanted).await
}

async fn delete(person: &Person, id: DealId, from: &DealFacts) -> Result<Sales, Refusal> {
    let path = deal_delete(person.workspace, id);
    let wanted = DeleteDeal { from: from.clone() };
    person.device().post(&path, &wanted).await
}

async fn choose(person: &Person, member: MemberId, is_in: bool) -> Result<Sales, Refusal> {
    let path = sales_people(person.workspace);
    let to = SetSalesPerson { member, is_in };
    person.device().post(&path, &to).await
}

/// Whom a copy knows to see the deals.
fn flagged(copy: &Copy) -> Vec<MemberId> {
    let members = copy.records.iter().filter_map(|(key, record)| {
        let (RecordKey::Member { id }, Record::Member(it)) = (key, record) else {
            return None;
        };
        it.profile.sees_sales.then_some(*id)
    });
    members.collect()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_managers_and_whom_they_chose_see_them(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let (id, mine) = (content().into(), facts(rani.id));
    save(rani, id, &mine, None).await.unwrap();

    // Another company, nobody at all, and a member whom nobody chose.
    for person in [dewi, budi] {
        assert_eq!(list(person).await, Err(NOT_THERE));
        assert_eq!(save(person, id, &mine, None).await, Err(NOT_THERE));
        assert_eq!(delete(person, id, &mine).await, Err(NOT_THERE));
        assert_eq!(choose(person, person.id, true).await, Err(NOT_THERE));
    }
    assert_eq!(list(sari).await.unwrap().deals.len(), 0);
    let (status, _) = sari.get(&sales(rani.workspace)).await;
    assert_eq!(status, 404);
    let path = sales(rani.workspace);
    assert_eq!(world.device().get::<Sales>(&path).await, Err(SIGNED_OUT));

    // She hears of it at once, and nobody else does.
    let (mut hers, mut his) = (dewi.copy().await, budi.copy().await);
    let (mut live, mut quiet) = (dewi.follow(&hers).await, budi.follow(&his).await);
    assert_eq!(flagged(&hers), []);
    for _ in 0..2 {
        let told = choose(rani, dewi.id, true).await.unwrap();
        assert_eq!(told.people, [dewi.id]);
    }
    let seq = rani.snapshot().await.seq;
    assert_eq!(seq.0, hers.cursor.0 + 1, "asking twice is nothing");
    hers.follow_to(&mut live, seq).await;
    his.follow_to(&mut quiet, seq).await;
    assert_eq!(flagged(&hers), [dewi.id]);
    assert_eq!(flagged(&his), []);
    assert_eq!(flagged(&rani.copy().await), []);
    hers.must_match(dewi).await;
    his.must_match(budi).await;
    assert_eq!(list(dewi).await.unwrap().deals[0].facts, mine);
    assert_eq!(choose(dewi, budi.id, true).await, Err(NOT_THERE));

    // And when it is over.
    assert_eq!(choose(rani, dewi.id, false).await.unwrap().people.len(), 0);
    let seq = rani.snapshot().await.seq;
    hers.follow_to(&mut live, seq).await;
    assert_eq!(flagged(&hers), []);
    assert_eq!(list(dewi).await, Err(NOT_THERE));

    let page: AuditPage = rani
        .device()
        .get(&audit(rani.workspace, None))
        .await
        .unwrap();
    let noted = page.entries.iter().rev().filter_map(|it| match &it.what {
        Audited::SalesAccess { member, is_on } => Some((it.by, *member, *is_on)),
        _ => None,
    });
    let noted: Vec<_> = noted.collect();
    assert_eq!(noted, [(rani.id, dewi.id, true), (rani.id, dewi.id, false)]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn guests_never_see_them(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    choose(rani, dewi.id, true).await.unwrap();
    for person in [dewi, budi] {
        rani.act(gives(person.id, Access::Guest)).await;
    }
    assert_eq!(list(dewi).await, Err(NOT_THERE));
    assert_eq!(choose(rani, budi.id, true).await.unwrap().people.len(), 0);
    assert_eq!(list(budi).await, Err(NOT_THERE));
    let hers = facts(dewi.id);
    assert_eq!(
        save(rani, content().into(), &hers, None).await,
        Err(CHANGED)
    );
    // Being chosen ended with it.
    rani.act(gives(dewi.id, Access::Member)).await;
    assert_eq!(list(dewi).await, Err(NOT_THERE));
    choose(rani, dewi.id, true).await.unwrap();
    rani.act(Command::DeactivateMember { member: dewi.id })
        .await;
    rani.act(Command::RestoreMember { member: dewi.id }).await;
    assert_eq!(list(rani).await.unwrap().people.len(), 0);

    rani.act(gives(budi.id, Access::Admin)).await;
    assert!(list(budi).await.is_ok());
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;
    assert!(list(budi).await.is_err());
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_deal_is_written_changed_and_brought_back(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    choose(rani, dewi.id, true).await.unwrap();
    let seq = rani.snapshot().await.seq;
    let (id, lead) = (content().into(), facts(rani.id));
    let mut since = None;
    // An answer that got lost makes no second one.
    for _ in 0..2 {
        let told = save(rani, id, &lead, None).await.unwrap();
        assert_eq!(told.deals.len(), 1);
        assert_eq!((told.deals[0].id, &told.deals[0].facts), (id, &lead));
        assert_eq!(
            *since.get_or_insert(told.deals[0].since),
            told.deals[0].since
        );
    }

    // Only another stage begins anew.
    let richer = DealFacts {
        value: 30_000_000,
        owner: dewi.id,
        ..lead.clone()
    };
    let told = save(dewi, id, &richer, Some(&lead)).await.unwrap();
    assert_eq!(Some(told.deals[0].since), since);
    let won = DealFacts {
        stage: DealStage::Won,
        ..richer.clone()
    };
    for _ in 0..2 {
        let told = save(dewi, id, &won, Some(&richer)).await.unwrap();
        assert!(Some(told.deals[0].since) > since);
    }

    // Whoever began with something older, or took it for new, is told.
    let lost = DealFacts {
        stage: DealStage::Lost,
        ..lead.clone()
    };
    assert_eq!(save(rani, id, &lost, Some(&lead)).await, Err(CHANGED));
    assert_eq!(save(rani, id, &lost, None).await, Err(CHANGED));
    assert_eq!(list(rani).await.unwrap().deals[0].facts, won);

    assert_eq!(delete(rani, id, &lead).await, Err(CHANGED));
    for _ in 0..2 {
        let told = delete(rani, id, &won).await.unwrap();
        assert_eq!(told.deals.len(), 0);
    }
    assert_eq!(save(dewi, id, &lost, Some(&won)).await, Err(CHANGED));
    assert_eq!(save(rani, id, &won, None).await.unwrap().deals.len(), 1);
    assert_eq!(rani.snapshot().await.seq, seq, "nobody hears of deals");

    // The one that changed last comes first.
    let other = content().into();
    save(rani, other, &lead, None).await.unwrap();
    let ids: Vec<_> = list(rani).await.unwrap().deals;
    assert_eq!(ids.iter().map(|it| it.id).collect::<Vec<_>>(), [other, id]);

    // Who may no longer see them keeps what they had, and gets nothing new.
    choose(rani, dewi.id, false).await.unwrap();
    let back = DealFacts {
        stage: DealStage::Lead,
        ..won.clone()
    };
    assert!(save(rani, id, &back, Some(&won)).await.is_ok());
    let hers = facts(dewi.id);
    assert_eq!(save(rani, other, &hers, Some(&lead)).await, Err(CHANGED));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_makes_no_sense_is_refused(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, sari) = (&world.rani, &world.sari);
    let good = facts(rani.id);
    let long = |most: usize| "a".repeat(most + 1);
    let bad = [
        DealFacts {
            client: "  ".to_owned(),
            ..good.clone()
        },
        DealFacts {
            client: long(limits::DEAL_CLIENT),
            ..good.clone()
        },
        DealFacts {
            title: String::new(),
            ..good.clone()
        },
        DealFacts {
            title: long(limits::DEAL_TITLE),
            ..good.clone()
        },
        DealFacts {
            value: -1,
            ..good.clone()
        },
        DealFacts {
            value: limits::DEAL_VALUE + 1,
            ..good.clone()
        },
        DealFacts {
            contact: long(limits::DEAL_CONTACT),
            ..good.clone()
        },
        DealFacts {
            stage: DealStage::Unknown,
            ..good.clone()
        },
    ];
    for facts in bad {
        let told = save(rani, content().into(), &facts, None).await;
        assert_eq!(told, Err(MALFORMED), "{facts:?}");
    }
    assert_eq!(world.number(DEALS).await, 0);
    let wide = DealFacts {
        client: "  PT   Maju ".to_owned(),
        value: limits::DEAL_VALUE,
        ..good.clone()
    };
    let told = save(rani, content().into(), &wide, None).await.unwrap();
    assert_eq!(told.deals[0].facts.client, "PT Maju");

    // The same number in two companies is two deals.
    let id = told.deals[0].id;
    save(sari, id, &facts(sari.id), None).await.unwrap();
    assert_eq!(list(rani).await.unwrap(), told);

    world
        .run(
            "INSERT INTO deals (workspace_id, id, client, title, value, stage, owner_id, since)
            SELECT m.workspace_id, i, 'PT', 'Kerja', 1, 'lead', m.id, now()
            FROM members m, generate_series(1, 999) AS i WHERE m.name = 'Rani'",
        )
        .await;
    assert_eq!(list(rani).await.unwrap().deals.len(), limits::DEALS);
    let (one, more) = (DealId::new(1).unwrap(), content().into());
    assert_eq!(save(rani, more, &good, None).await, Err(FULL));
    let first = list(rani).await.unwrap().deals;
    let first = first.into_iter().find(|it| it.id == one).unwrap();
    delete(rani, one, &first.facts).await.unwrap();
    assert!(save(rani, more, &good, None).await.is_ok());
    assert_eq!(save(rani, one, &good, None).await, Err(FULL));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_deal_has_a_contact_and_a_project_that_its_writer_sees(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    choose(rani, dewi.id, true).await.unwrap();
    let gudang = rani.project("Gudang").await;
    let restrict = Command::ChangeProject {
        project: gudang,
        to: ProjectField::Restricted {
            is_restricted: true,
        },
        only_if: None,
    };
    rani.act(restrict).await;
    let (id, plain) = (content().into(), facts(rani.id));
    let linked = DealFacts {
        contact: "Bu Rina, 0812 000".to_owned(),
        project: Some(gudang),
        ..plain.clone()
    };
    assert_eq!(save(dewi, id, &linked, None).await, Err(CHANGED));
    save(rani, id, &linked, None).await.unwrap();
    // Whoever does not see the project still changes the rest.
    let richer = DealFacts {
        value: 30_000_000,
        ..linked.clone()
    };
    let told = save(dewi, id, &richer, Some(&linked)).await.unwrap();
    assert_eq!(told.deals[0].facts, richer);
    let strange = DealFacts {
        project: ProjectId::new(77),
        ..plain.clone()
    };
    let told = save(rani, content().into(), &strange, None).await;
    assert_eq!(told, Err(CHANGED));

    // An application that knows neither takes nothing away.
    let older = DealFacts {
        value: 30_000_000,
        ..plain.clone()
    };
    assert_eq!(save(dewi, id, &plain, Some(&older)).await, Err(CHANGED));
    let told = save(dewi, id, &older, Some(&richer)).await.unwrap();
    assert_eq!(told.deals[0].facts, older);
    assert_eq!(save(dewi, id, &linked, Some(&older)).await, Err(CHANGED));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_deleted_deal_goes_after_a_month(pool: PgPool) {
    let mut world = World::new(pool).await;
    let ids: [DealId; 3] = std::array::from_fn(|_| content().into());
    for id in ids {
        save(&world.rani, id, &facts(world.rani.id), None)
            .await
            .unwrap();
    }
    let mine = facts(world.rani.id);
    delete(&world.rani, ids[0], &mine).await.unwrap();
    world
        .run(
            "UPDATE deals SET deleted_at = now() - interval '31 days' WHERE deleted_at IS NOT NULL",
        )
        .await;
    delete(&world.rani, ids[1], &mine).await.unwrap();
    world.restart().await;
    world.until(DEALS, 2).await;
    let told = list(&world.rani).await.unwrap();
    assert_eq!(told.deals.len(), 1);
    assert_eq!(told.deals[0].id, ids[2]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_contact_is_written_changed_and_brought_back(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, sari) = (&world.rani, &world.dewi, &world.sari);
    let (id, first) = (content().into(), rina());
    // Only whoever sees the deals, and another company has its own.
    assert_eq!(known(dewi).await, Err(NOT_THERE));
    assert_eq!(note(dewi, id, &first, None).await, Err(NOT_THERE));
    assert_eq!(forget(dewi, id, &first).await, Err(NOT_THERE));
    choose(rani, dewi.id, true).await.unwrap();
    // An answer that got lost makes no second one.
    for _ in 0..2 {
        let told = note(dewi, id, &first, None).await.unwrap().contacts;
        assert_eq!(told.len(), 1);
        assert_eq!((told[0].id, &told[0].facts), (id, &first));
    }
    assert_eq!(known(sari).await.unwrap().contacts.len(), 0);

    let moved = ContactFacts {
        phone: String::new(),
        ..first.clone()
    };
    note(rani, id, &moved, Some(&first)).await.unwrap();
    assert_eq!(note(dewi, id, &first, None).await, Err(CHANGED));
    let other = ContactFacts {
        job: String::new(),
        ..first.clone()
    };
    assert_eq!(note(dewi, id, &other, Some(&first)).await, Err(CHANGED));
    assert_eq!(forget(dewi, id, &first).await, Err(CHANGED));
    for _ in 0..2 {
        let left = forget(dewi, id, &moved).await.unwrap();
        assert_eq!(left.contacts.len(), 0);
    }
    assert_eq!(note(dewi, id, &first, Some(&moved)).await, Err(CHANGED));
    let back = note(dewi, id, &moved, None).await.unwrap();
    assert_eq!(back.contacts[0].facts, moved);

    let long = |most: usize| "a".repeat(most + 1);
    let mut bad = vec![ContactFacts::default(); 5];
    bad[1].name = long(limits::CONTACT_NAME);
    bad[2].name = "A\u{7}".to_owned();
    (bad[3].name, bad[3].phone) = ("A".to_owned(), long(limits::CONTACT_PHONE));
    (bad[4].name, bad[4].email) = ("A".to_owned(), long(limits::CONTACT_EMAIL));
    for facts in &bad {
        let told = note(rani, content().into(), facts, None).await;
        assert_eq!(told, Err(MALFORMED), "{facts:?}");
    }

    world
        .run(
            "INSERT INTO sales_contacts (workspace_id, id, name)
            SELECT m.workspace_id, i, 'aba' FROM members m, generate_series(1, 999) AS i
            WHERE m.name = 'Rani'",
        )
        .await;
    let all = known(rani).await.unwrap().contacts;
    assert_eq!(all.len(), limits::CONTACTS);
    assert_eq!(all.last().unwrap().id, id, "by name");
    assert_eq!(note(rani, content().into(), &first, None).await, Err(FULL));
    assert!(note(rani, id, &first, Some(&moved)).await.is_ok());
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_deal_points_to_a_contact_and_a_day(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (deal, person) = (content().into(), content().into());
    let plain = facts(world.rani.id);
    let whole = DealFacts {
        person: Some(person),
        due: Day::new(20_900),
        ..plain.clone()
    };
    assert_eq!(save(&world.rani, deal, &whole, None).await, Err(CHANGED));
    note(&world.sari, person, &rina(), None).await.unwrap();
    assert_eq!(save(&world.rani, deal, &whole, None).await, Err(CHANGED));
    note(&world.rani, person, &rina(), None).await.unwrap();
    let told = save(&world.rani, deal, &whole, None).await.unwrap();
    assert_eq!(told.deals[0].facts, whole);
    let later = DealFacts {
        due: Day::new(20_930),
        ..whole.clone()
    };

    // A deleted one stays where it is, and nothing new gets it.
    forget(&world.rani, person, &rina()).await.unwrap();
    let told = save(&world.rani, deal, &later, Some(&whole)).await.unwrap();
    assert_eq!(told.deals[0].facts, later);
    let other = save(&world.rani, content().into(), &whole, None).await;
    assert_eq!(other, Err(CHANGED));

    // After a month the deal goes on without it.
    world
        .run("UPDATE sales_contacts SET deleted_at = now() - interval '31 days' WHERE deleted_at IS NOT NULL")
        .await;
    world.restart().await;
    world.until("SELECT count(*) FROM sales_contacts", 1).await;
    let left = DealFacts {
        person: None,
        ..later
    };
    assert_eq!(list(&world.rani).await.unwrap().deals[0].facts, left);
}

#[sqlx::test(migrations = false)]
async fn what_deals_said_about_a_contact_becomes_one(pool: PgPool) {
    let older = MIGRATOR.iter().filter(|it| it.version < 27).cloned();
    let older = Migrator::with_migrations(older.collect());
    older.run(&pool).await.unwrap();
    dev_seed(&pool).await.unwrap();
    let old = "
        INSERT INTO deals (workspace_id, id, client, title, value, stage, owner_id, since, contact,
            deleted_at)
        SELECT m.workspace_id, it.id, client, 'Kerja', 1, 'lead', m.id, now(), it.contact,
            CASE WHEN is_gone THEN now() END
        FROM members m, (VALUES (1, 'PT Maju', 'Rina', false), (2, 'PT Maju', 'Rina', false),
            (3, 'PT Lain', 'Rina', false), (4, 'PT Maju', '', false),
            (5, 'PT Maju', 'Budi', true), (6, 'PT MAJU', 'rina', false)) AS it (id, client, contact, is_gone)
        WHERE m.name = 'Rani'
    ";
    pool.execute(old).await.unwrap();
    MIGRATOR.run(&pool).await.unwrap();
    let deals = "
        SELECT concat_ws('|', d.id, d.contact, c.id, c.client, c.name) FROM deals d
        LEFT JOIN sales_contacts c ON c.workspace_id = d.workspace_id AND c.id = d.contact_id
        ORDER BY d.id
    ";
    let deals = sqlx::query_scalar::<_, String>(deals).fetch_all(&pool);
    let wanted = [
        "1||1|PT Maju|Rina",
        "2||1|PT Maju|Rina",
        "3||3|PT Lain|Rina",
        "4|",
        "5|Budi",
        "6||1|PT Maju|Rina",
    ];
    assert_eq!(deals.await.unwrap(), wanted);
}
