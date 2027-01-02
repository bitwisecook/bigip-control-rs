// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::inventory::{
    Batch, Coverage, Domain, Edge, Head, Inventory, InventoryError, Key, Lookup, Manifest, Origin,
    Pin, ProducerGrant, Publication, Query, ReadGrant, Row, Time, View, Visibility,
};
use serde_json::json;

const NOW: Time = Time(100);

fn domain() -> Domain {
    Domain {
        source: "fixture-member-reader".into(),
        tenant: "commerce".into(),
        site: "east".into(),
        authority: "edge".into(),
        view: View::Running,
        kind: "ltm/virtual".into(),
    }
}

fn key(name: &str) -> Key {
    Key {
        member_incarnation: "member#1".into(),
        partition: "Commerce".into(),
        native_id: name.into(),
    }
}

fn row(name: &str) -> Row {
    Row {
        key: key(name),
        domain: domain(),
        revision: "member@14".into(),
        observed: Time(97),
        fields: BTreeMap::from([
            ("port".into(), json!(443)),
            ("description".into(), json!("fixture")),
        ]),
        edges: BTreeSet::new(),
    }
}

fn origin() -> Origin {
    Origin {
        source_incarnation: "archive-fixture#1".into(),
        revision: "capture@14".into(),
        decoder: "tmsh-fixture".into(),
        decoder_version: "2".into(),
        opened: Time(95),
        closed: Time(98),
        expires: Time(120),
    }
}

fn grant(visibility: Visibility, epoch: u64) -> ReadGrant {
    ReadGrant {
        domain: domain(),
        fields: ["port".into()].into(),
        relations: ["uses".into()].into(),
        epoch,
        expires: Time(115),
        visibility,
    }
}

fn query() -> Query {
    Query {
        matches: BTreeMap::new(),
        fields: ["port".into()].into(),
        relations: BTreeSet::new(),
        limit: 1,
    }
}

fn setup() -> Inventory {
    let mut store = Inventory::default();
    store
        .authorize_producer(
            domain(),
            ProducerGrant {
                principal: "collector".into(),
                epoch: 1,
                expires: Time(110),
            },
        )
        .unwrap();
    store
        .authorize_reader("owner", grant(Visibility::All, 1))
        .unwrap();
    store
}

fn prepare(rows: Vec<Row>, coverage: Publication) -> (Batch, Manifest) {
    let batch = Batch::new(rows, ["port".into(), "description".into()].into(), coverage).unwrap();
    let manifest = Manifest {
        origin: origin(),
        parts: BTreeMap::from([("part-1".into(), batch.receipt().unwrap())]),
        coverage,
    };
    (batch, manifest)
}

fn publish(
    store: &mut Inventory,
    expected: Option<&Pin>,
    rows: Vec<Row>,
    coverage: Publication,
) -> Pin {
    let (batch, manifest) = prepare(rows, coverage);
    let stage = store.begin(&domain(), "collector", expected, NOW).unwrap();
    store.stage(&stage, "part-1", batch, NOW).unwrap();
    store.publish(&stage, manifest, NOW).unwrap()
}

#[test]
fn copied_cursor_never_crosses_a_reader_boundary() {
    let mut store = setup();
    store
        .authorize_reader("second", grant(Visibility::All, 1))
        .unwrap();
    let pin = publish(
        &mut store,
        None,
        vec![row("a"), row("b")],
        Publication::Complete,
    );
    let query = query();
    let page = store.query("owner", &pin, &query, None, NOW).unwrap();
    let cursor = page.next.unwrap();
    let copied = store.query("second", &pin, &query, Some(&cursor), NOW);
    assert_eq!(copied.unwrap_err(), InventoryError::Cursor);
}

#[test]
fn scoped_reads_filter_rows_links_and_selector_fields() {
    let mut store = setup();
    let mut visible = row("visible");
    visible.edges.insert(Edge {
        relation: "uses".into(),
        destination: key("hidden"),
    });
    let pin = publish(
        &mut store,
        None,
        vec![visible, row("hidden")],
        Publication::Complete,
    );
    store
        .authorize_reader(
            "filtered",
            grant(Visibility::Keys([key("visible")].into()), 1),
        )
        .unwrap();
    let mut query = query();
    query.relations.insert("uses".into());
    let page = store.query("filtered", &pin, &query, None, NOW).unwrap();
    assert_eq!(page.rows.len(), 1);
    assert_eq!(page.rows[0].key, key("visible"));
    assert_eq!(
        page.rows[0].fields,
        BTreeMap::from([("port".into(), json!(443))])
    );
    assert!(page.rows[0].edges.is_empty());
    assert_eq!(page.coverage, Coverage::Partial);
    assert!(page.next.is_none());
    assert_eq!(
        store.get("filtered", &pin, &key("hidden"), &query, NOW),
        Ok(Lookup::Unknown)
    );
    assert_eq!(
        store.get("filtered", &pin, &key("never-there"), &query, NOW),
        Ok(Lookup::Unknown)
    );
    query.matches.insert("description".into(), json!("guess"));
    assert_eq!(
        store
            .query("filtered", &pin, &query, None, NOW)
            .unwrap_err(),
        InventoryError::Denied
    );
}

#[test]
fn continuation_binds_query_exactly_and_revokes_at_the_next_access_epoch() {
    let mut store = setup();
    let pin = publish(
        &mut store,
        None,
        vec![row("c"), row("a"), row("b")],
        Publication::Complete,
    );
    let query = query();
    let first = store.query("owner", &pin, &query, None, NOW).unwrap();
    assert_eq!(first.rows[0].key, key("a"));
    assert_eq!(first.coverage, Coverage::Partial);
    let cursor = first.next.unwrap();
    let page = store
        .query("owner", &pin, &query, Some(&cursor), NOW)
        .unwrap();
    assert_eq!(page.rows[0].key, key("b"));
    let changed = Query {
        limit: 2,
        ..query.clone()
    };
    assert_eq!(
        store
            .query("owner", &pin, &changed, Some(&cursor), NOW)
            .unwrap_err(),
        InventoryError::Cursor
    );
    store
        .authorize_reader("owner", grant(Visibility::Keys([key("c")].into()), 2))
        .unwrap();
    assert_eq!(
        store
            .query("owner", &pin, &query, Some(&cursor), NOW)
            .unwrap_err(),
        InventoryError::Cursor
    );
    assert_eq!(
        store.get("owner", &pin, &key("b"), &query, NOW),
        Ok(Lookup::Unknown)
    );
    assert_eq!(
        store.query("owner", &pin, &query, None, NOW).unwrap().rows[0].key,
        key("c")
    );
}

#[test]
fn partial_publication_keeps_the_complete_head_and_proves_no_absence() {
    let mut store = setup();
    let full = publish(
        &mut store,
        None,
        vec![row("present")],
        Publication::Complete,
    );
    let partial = publish(&mut store, Some(&full), vec![], Publication::Partial);
    assert_eq!(
        store.head("owner", &domain(), Head::Latest, NOW),
        Ok(&partial)
    );
    assert_eq!(
        store.head("owner", &domain(), Head::Complete, NOW),
        Ok(&full)
    );
    let query = query();
    assert_eq!(
        store.get("owner", &partial, &key("present"), &query, NOW),
        Ok(Lookup::Unknown)
    );
    assert_eq!(
        store.get("owner", &full, &key("never-there"), &query, NOW),
        Ok(Lookup::Absent)
    );
    assert!(matches!(
        store.get("owner", &full, &key("present"), &query, NOW),
        Ok(Lookup::Found { .. })
    ));
}

#[test]
fn stale_and_conflicting_publications_cannot_change_visible_inventory() {
    let mut store = setup();
    let full = publish(
        &mut store,
        None,
        vec![row("present")],
        Publication::Complete,
    );
    let (batch, manifest) = prepare(vec![row("replacement")], Publication::Complete);
    let old_stage = store
        .begin(&domain(), "collector", Some(&full), NOW)
        .unwrap();
    store
        .stage(&old_stage, "part-1", batch.clone(), NOW)
        .unwrap();
    let stage = store
        .begin(&domain(), "collector", Some(&full), NOW)
        .unwrap();
    assert_eq!(store.head("owner", &domain(), Head::Latest, NOW), Ok(&full));
    assert_eq!(
        store.publish(&old_stage, manifest.clone(), NOW),
        Err(InventoryError::Stale)
    );
    assert_eq!(
        store.publish(&stage, manifest.clone(), NOW),
        Err(InventoryError::Conflict)
    );
    let receipt = store.stage(&stage, "part-1", batch.clone(), NOW).unwrap();
    assert_eq!(store.stage(&stage, "part-1", batch, NOW), Ok(receipt));
    let (other, _) = prepare(vec![row("wrong")], Publication::Complete);
    assert_eq!(
        store.stage(&stage, "part-1", other, NOW),
        Err(InventoryError::Conflict)
    );
    let pin = store.publish(&stage, manifest.clone(), NOW).unwrap();
    assert_eq!(
        store.publish(&stage, manifest.clone(), NOW),
        Ok(pin.clone())
    );
    assert_eq!(
        store.publish(
            &stage,
            Manifest {
                coverage: Publication::Partial,
                ..manifest
            },
            NOW
        ),
        Err(InventoryError::Conflict)
    );
    assert_eq!(store.head("owner", &domain(), Head::Latest, NOW), Ok(&pin));
}

#[test]
fn clipping_evidence_and_wrong_scope_block_publication() {
    let mut store = setup();
    let (partial, manifest) = prepare(vec![], Publication::Partial);
    let stage = store.begin(&domain(), "collector", None, NOW).unwrap();
    store.stage(&stage, "part-1", partial, NOW).unwrap();
    assert_eq!(
        store.publish(
            &stage,
            Manifest {
                coverage: Publication::Complete,
                ..manifest
            },
            NOW
        ),
        Err(InventoryError::Conflict)
    );
    assert_eq!(
        store.head("owner", &domain(), Head::Latest, NOW),
        Err(InventoryError::Missing)
    );
    store.discard(&stage, NOW).unwrap();

    let mut foreign = row("foreign");
    foreign.domain.tenant = "other".into();
    let (batch, manifest) = prepare(vec![foreign], Publication::Complete);
    let stage = store.begin(&domain(), "collector", None, NOW).unwrap();
    store.stage(&stage, "part-1", batch, NOW).unwrap();
    assert_eq!(
        store.publish(&stage, manifest, NOW),
        Err(InventoryError::Conflict)
    );
    assert_eq!(
        store.head("owner", &domain(), Head::Latest, NOW),
        Err(InventoryError::Missing)
    );
}
