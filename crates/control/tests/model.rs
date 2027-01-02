// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The generated types of `bigip_control::model`, over the fixture device.

use bigip_control::blocking::{self, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::model::{self, Access, ltm};
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, FieldState, View, pool};
use bigip_transport_fixture::Device;

const POOL: &str = "/P/checkout";
const WEB1: &str = "/P/web1:8443";
const WEB2: &str = "/P/web2:8443";

fn opened() -> Result<(Device, blocking::Device), Error> {
    let device = Device::with_pool(POOL, &[(WEB1, 2), (WEB2, 3)]);
    let adaptor = blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(device.clone())),
        )],
        Providers::in_memory(),
    )?;
    Ok((device, adaptor.device("east-a")?))
}

fn loaded() -> Result<View, Error> {
    opened()?.1.load(&Call::new(), &[pool(POOL)])
}

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    result.expect_err("an error").problem().code.clone()
}

#[cfg(feature = "model-net")]
#[test]
fn a_vlan_group_keeps_typed_tunnel_members_and_exposes_mixed_targets() -> Result<(), Error> {
    use bigip_control::Read;
    use bigip_control::driver::archive::{ArchiveDriver, Format};
    use bigip_control::model::{Any, Links, net};

    let archive = ArchiveDriver::new(Connection::bytes(
        "members.scf",
        include_bytes!("../../../fixtures/objects/vlan-group-members.scf").to_vec(),
    ));
    let driver = blocking::Driver::archive(&archive, Some(Format::Scf), None);
    let adaptor = blocking::Adaptor::open([("archive", driver)], Providers::in_memory())?;
    let view = adaptor.device("archive")?.load(
        &Call::new(),
        Read::kind("net/vlan-group").follow("members").whole(),
    )?;
    let groups = model::all::<net::VlanGroup>(&view)?;
    let group = groups["/Common/mixed"];
    let tunnels: Links<'_, net::TunnelsTunnel<'_>> = group.members()?;
    let [tunnel] = tunnels
        .iter()
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .unwrap();
    assert_eq!(tunnel.name(), Some("/Common/offline-vxlan"));
    assert_eq!(tunnel.key()?, Some(801));
    assert_eq!(
        tunnels.names().map(String::from).collect::<Vec<_>>(),
        ["/Common/offline-vxlan"]
    );

    let mixed: Links<'_, Any<'_>> = group.member_targets()?;
    let [vlan] = mixed
        .of::<net::Vlan>()
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .unwrap();
    assert_eq!(vlan.name(), Some("/Common/application"));
    assert_eq!(vlan.tag()?.and_then(model::OrKeyword::value), Some(230));
    assert_eq!(
        mixed.names().map(String::from).collect::<Vec<_>>(),
        ["/Common/application", "/Common/offline-vxlan"]
    );
    Ok(())
}

#[test]
fn a_type_reads_typed_fields_of_an_observation() -> Result<(), Error> {
    let view = loaded()?;
    let checkout: ltm::Pool = model::get(&view, &pool(POOL))?;
    assert_eq!(checkout.name(), Some(POOL));
    assert_eq!(
        checkout
            .load_balancing_mode()?
            .as_ref()
            .map(ltm::PoolLoadBalancingMode::as_str),
        Some("round-robin")
    );
    assert_eq!(checkout.description()?, None);
    let members = checkout.members()?;
    assert_eq!(members.keys().copied().collect::<Vec<_>>(), [WEB1, WEB2]);
    let member: ltm::PoolMember = members[WEB1];
    assert_eq!(member.ratio()?, Some(2));
    assert_eq!(members[WEB2].ratio()?, Some(3));
    assert_eq!(member.node_name()?.as_deref(), Some("/P/web1"));
    let all = model::all::<ltm::Pool>(&view).unwrap();
    assert_eq!(all.into_iter().collect::<Vec<_>>(), [(POOL, checkout)]);
    Ok(())
}

#[test]
fn a_field_that_the_load_did_not_read_is_an_error_not_none() -> Result<(), Error> {
    let view = loaded()?;
    let checkout: ltm::Pool = model::get(&view, &pool(POOL))?;
    assert!(matches!(
        checkout.field_state("traffic-acceleration-status"),
        FieldState::Unread(_)
    ));
    assert_eq!(
        code(checkout.traffic_acceleration_status()),
        "bigip.view.not-loaded"
    );
    let missing = ltm::Pool::KIND;
    let other = bigip_control::ObjectRef::new(missing, "/P/nowhere");
    assert_eq!(
        code(model::get::<ltm::Pool>(&view, &other)),
        "bigip.view.not-loaded"
    );
    Ok(())
}

#[test]
fn a_type_refuses_an_observation_of_another_kind() -> Result<(), Error> {
    let view = loaded()?;
    let object = view.get(&pool(POOL)).expect("the pool");
    assert_eq!(code(ltm::Virtual::try_from(object)), "bigip.view.kind");
    assert!(ltm::Pool::try_from(object).is_ok());
    let (_, device) = opened()?;
    let mut tx = device.transaction(None);
    let virtual_key = device.key(ltm::Virtual::KIND, "/P/checkout")?;
    assert_eq!(
        code(ltm::PoolEdit::new(&mut tx, &virtual_key)),
        "bigip.view.kind"
    );
    Ok(())
}

#[test]
fn an_edit_type_sets_and_clears_through_the_transaction() -> Result<(), Error> {
    let (fixture, device) = opened()?;
    let mut tx = device.transaction(None);
    let mut edit = ltm::PoolEdit::new(&mut tx, &pool(POOL))?;
    edit.members().at(WEB1).set_ratio(7);
    edit.members().at(WEB2).clear_ratio();
    assert!(tx.commit(&Call::new())?.is_committed());
    assert_eq!(fixture.ratio(POOL, WEB1), Some(7));
    assert_eq!(fixture.ratio(POOL, WEB2), Some(1));
    Ok(())
}

#[test]
fn an_edit_of_a_pool_field_is_in_the_preview() -> Result<(), Error> {
    // The fixture device writes only members, so this checks the preview.
    let (_, device) = opened()?;
    let mut tx = device.transaction(None);
    ltm::PoolEdit::new(&mut tx, &pool(POOL))?.set_description("checkout");
    tx.load(&Call::new())?;
    let paths: Vec<Vec<String>> = tx
        .preview()
        .differences
        .iter()
        .map(|d| d.path.0.iter().map(ToString::to_string).collect())
        .collect();
    assert_eq!(paths, [["description"]]);
    Ok(())
}

#[test]
fn a_field_that_the_device_sets_has_no_edit() {
    let source = include_str!("../src/model/ltm.rs");
    assert!(source.contains("pub fn fw_active(&self)"));
    assert!(!source.contains("fn set_fw_active("));
    assert!(source.contains("pub fn set_load_balancing_mode("));
    assert!(source.contains("pub fn clear_load_balancing_mode("));
    assert_eq!(
        (ltm::Pool::KIND, ltm::PoolEdit::KIND),
        ("ltm/pool", "ltm/pool")
    );
    assert_eq!(ltm::Pool::ACCESS, Access::Manage);
}

#[test]
fn the_types_come_from_the_catalogue_of_the_library() {
    assert_eq!(
        model::CATALOGUE,
        format!("sha256:{}", bigip_adaptor::catalogue().digest())
    );
    assert!(model::MODULES.contains(&"ltm"));
}
