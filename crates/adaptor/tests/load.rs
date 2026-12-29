// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A load of whole kinds through the codecs, with the links that it follows.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};

use bigip_adaptor::appliance::preview;
use bigip_adaptor::codec::archive::ArchiveCodec;
use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::inventory::{Inventory, Query};
use bigip_adaptor::{Bound, Read, ReadPlan, Source, View, kinds};
use bigip_call::{Call, Class, Problem};
use bigip_object::{Endpoint, Kind, Object, ObjectRef, Reason, Value, Via, name};
use bigip_planner::{Edit, FieldPath};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest};
use bigip_transport_file::Bytes;
use serde_json::{Value as Json, json};

const TEXT: &str = include_str!("../../../fixtures/objects/checkout.conf");
const REST: &str = include_str!("../../../fixtures/objects/checkout.json");
const FOLLOW: [&str; 4] = [
    "default-pool.members.node",
    "default-pool.monitor",
    "rules",
    "default-pool.members.node.monitor",
];
const VIRTUAL: &str = "ltm virtual";
const POOL: &str = "ltm pool";
const MEMBER: &str = "ltm pool members";
const NODE: &str = "ltm node";
const RULE: &str = "ltm rule";

/// Answers from the fixture, with two objects on each page.
struct Device {
    collections: BTreeMap<String, Vec<Json>>,
    /// Change a pool before this many reads of the pools.
    changes: Mutex<u64>,
}

impl Device {
    fn new(changes: u64) -> Self {
        Self {
            collections: serde_json::from_str(REST).unwrap(),
            changes: Mutex::new(changes),
        }
    }

    fn answer(&self, uri: &str) -> Json {
        let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
        let path = path.strip_prefix("/mgmt/tm/").unwrap();
        if path == "ltm/monitor" {
            let monitors = self.collections.keys().filter(|k| k.starts_with("ltm/mon"));
            let link = |path| format!("https://localhost/mgmt/tm/{path}?ver=21.1.0");
            let items = monitors.map(|k| json!({"reference": {"link": link(k)}}));
            return json!({"kind": "index", "items": items.collect::<Vec<_>>()});
        }
        assert!(query.starts_with("expandSubcollections=true&"), "{uri}");
        let skip: usize = query.rsplit_once("%24skip=").unwrap().1.parse().unwrap();
        let mut items = self.collections[path].clone();
        let mut changes = self.changes.lock().unwrap();
        if path == "ltm/pool" && skip == 0 && *changes > 0 {
            *changes -= 1;
            items[0]["membersReference"]["items"][0]["generation"] = json!(100 + *changes);
        }
        let total = items.len();
        let page: Vec<_> = items.into_iter().skip(skip).take(2).collect();
        let last = path.rsplit('/').next().unwrap();
        let kind = format!("tm:{}:{last}collectionstate", path.replace('/', ":"));
        json!({"kind": kind, "totalItems": total, "items": page})
    }
}

impl HttpExchange for Device {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: self.answer(&request.path).to_string().into_bytes(),
        })
    }
}

/// Answers `list` with the stanzas of the saved text for the component.
struct Shell;

impl TmshCarrier for Shell {
    fn run(&self, _call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let command = request.command.as_deref().unwrap_or_default();
        let component = command
            .strip_prefix("cd / ; list ")
            .and_then(|rest| rest.strip_suffix(" all-properties"))
            .and_then(|rest| rest.strip_suffix(" recursive"))
            .unwrap();
        let (stanzas, _) = bigip_conf_tree::tmsh::stanzas(TEXT);
        let header = format!("{component} ");
        let stdout = stanzas
            .iter()
            .filter(|stanza| stanza.header.starts_with(&header))
            .map(|stanza| &TEXT[stanza.start..stanza.end])
            .collect::<Vec<_>>()
            .join("\n");
        Ok(TmshReply {
            stdout,
            stderr: String::new(),
            exit: Some(0),
        })
    }
}

fn request(follow: &[&str], whole: bool) -> Read {
    Read {
        kinds: [Kind::new(VIRTUAL)].into(),
        follow: follow.iter().map(ToString::to_string).collect(),
        whole,
        ..Read::default()
    }
}

fn read(source: impl Source + 'static, read: &Read) -> Result<View, Problem> {
    bigip_adaptor::load(&Call::new(), "east", &Bound::Codec(Arc::new(source)), read)
}

fn load(source: impl Source + 'static, follow: &[&str], whole: bool) -> Result<View, Problem> {
    read(source, &request(follow, whole))
}

fn archive(text: &str) -> ArchiveCodec {
    ArchiveCodec::new(Arc::new(Bytes::new("bigip.conf", text.as_bytes().to_vec())))
}

fn rest(device: Device) -> RestCodec<Device> {
    RestCodec::new(device)
}

fn find<'v>(view: &'v View, kind: &str, name: &str) -> Object<'v> {
    view.get(&ObjectRef::new(kind, name)).unwrap()
}

/// The address and port of a pool member: its own address, or that of its node.
fn destination(member: Object<'_>) -> Option<Endpoint> {
    let address = member
        .value("address")
        .cloned()
        .or_else(|| member.link("node").ok()?.value("address").cloned());
    let Some(Value::Address(address)) = address else {
        return None;
    };
    let (_, port) = name::split_port(member.name()?)?;
    Some(Endpoint {
        address,
        port: port.parse().ok()?,
    })
}

/// All the facts about an object, except the names in its text.
fn show(object: Object<'_>) -> Vec<String> {
    let mut lines: Vec<_> = object
        .values()
        .map(|(field, value)| format!("{object} {field} = {value:?}"))
        .collect();
    let known = object.view().schema().get(object.kind());
    for field in known.into_iter().flat_map(|known| &known.fields) {
        match object.targets(&field.name) {
            Ok(targets) => {
                lines.extend(
                    targets
                        .iter()
                        .map(|t| format!("{object} {} -> {t}", field.name)),
                );
            }
            // The reason for a missing target can be different for text and
            // REST.
            Err(error) => lines.push(format!("{object} {} !> {:?}", field.name, error.target)),
        }
    }
    lines.push(object.to_string());
    lines
}

#[test]
fn an_archive_and_rest_give_the_same_objects_and_links() {
    let text = load(archive(TEXT), &FOLLOW, true).unwrap();
    let rest = load(rest(Device::new(0)), &FOLLOW, true).unwrap();
    for kind in [VIRTUAL, POOL, MEMBER, NODE, RULE] {
        let kind = Kind::new(kind);
        let lines = |view: &View| -> Vec<_> { view.of_kind(&kind).flat_map(show).collect() };
        // REST also returns the monitors that BIG-IP supplies. It does not
        // return the VLAN, because the read does not follow that link; an
        // archive gives every object. REST gives the session of a member with
        // a monitor as `monitor-enabled`, and the saved text leaves it out,
        // so the default applies. The state of a node is only in REST.
        let (text, rest) = (lines(&text), lines(&rest));
        let stated = |line: &&String| {
            let skipped = [
                " monitor -> ",
                " monitor !> ",
                " vlans -> ",
                " vlans !> ",
                " session = ",
                " state = ",
            ];
            !skipped.iter().any(|link| line.contains(link))
        };
        let (text, rest): (Vec<_>, Vec<_>) = (
            text.iter().filter(stated).collect(),
            rest.iter().filter(stated).collect(),
        );
        assert_ne!(text.len(), 0);
        assert_eq!(text, rest);
    }
    // tmsh `list` reads the same objects as the saved text, but only of the
    // kinds that the read names.
    let tmsh = load(TmshCodec::new(Shell), &FOLLOW, true).unwrap();
    for kind in [VIRTUAL, POOL, MEMBER, NODE, RULE] {
        let kind = Kind::new(kind);
        let lines = |view: &View| -> Vec<_> {
            let lines = view.of_kind(&kind).flat_map(show);
            lines.filter(|line| !line.contains(" vlans ")).collect()
        };
        assert_eq!(lines(&tmsh), lines(&text));
    }
    let pool = |view: &View| {
        let pool = find(view, POOL, "/Shop/blue");
        (
            pool.value("monitor").cloned(),
            pool.targets("monitor").map(|m| m.len()),
        )
    };
    assert_eq!(pool(&rest), (Some(1.into()), Ok(2)));
    let (least, monitors) = pool(&text);
    assert_eq!(least, Some(1.into()));
    assert_eq!(monitors.unwrap_err().reason, Reason::NotLoaded);
    // Each object keeps the facts of its load, with the source.
    let observed = |view: &View| {
        let checkout = find(view, VIRTUAL, "/Shop/checkout");
        checkout
            .observation()
            .unwrap()
            .provenance
            .source
            .to_string()
    };
    assert_eq!(
        (observed(&text), observed(&rest)),
        ("archive".into(), "rest".into())
    );

    let call = Call::new();
    for (view, source) in [(&text, "archive"), (&rest, "rest"), (&tmsh, "tmsh")] {
        let scan = Inventory::new(
            &call,
            view,
            Query {
                kind: Kind::new(POOL),
                partition: Some("Shop".into()),
                fields: Some(["monitor".into()].into()),
            },
        )
        .unwrap();
        let page = scan.page(&call, NonZeroUsize::MIN, None).unwrap();
        let [first] = page.rows.as_slice() else {
            panic!("expected one pool")
        };
        assert_eq!(first.key(), &ObjectRef::new(POOL, "/Shop/blue"));
        let mut fields = first.fields();
        let (field, state, provenance) = fields.next().unwrap();
        assert!(fields.next().is_none());
        assert_eq!(field, "monitor");
        assert_eq!(state, &view.observation(first.key()).unwrap().field(field));
        assert_eq!(&*provenance.source, source);
        assert!(page.next.is_some());
    }
}

#[test]
fn a_link_chain_reaches_an_address() {
    for view in [
        load(archive(TEXT), &FOLLOW, true).unwrap(),
        load(rest(Device::new(0)), &FOLLOW, true).unwrap(),
    ] {
        let server = find(&view, VIRTUAL, "/Shop/checkout");
        let pool = server.link("default-pool").unwrap();
        let ends: Vec<_> = pool.parts().map(destination).map(Option::unwrap).collect();
        let ends: Vec<_> = ends.iter().map(ToString::to_string).collect();
        assert_eq!(
            ends,
            ["10.3.29.10:8443", "10.3.29.11:8443", "2001:db8::99%5.8443"]
        );
        let stray = pool.parts().last().unwrap().link("node").unwrap_err();
        assert_eq!(stray.reason, Reason::NotFound);
        let broken = find(&view, VIRTUAL, "/Shop/checkout_v6");
        assert_eq!(
            broken.link("default-pool").unwrap_err().to_string(),
            "ltm virtual /Shop/checkout_v6 default-pool -> /Shop/gone: not found"
        );
        // The iRule uses a short name, and BIG-IP resolves it from the folder
        // of the virtual server.
        let green = find(&view, POOL, "/Shop/green");
        let uses: Vec<_> = green
            .used_by()
            .map(|u| (u.object.to_string(), u.field, u.via))
            .collect();
        assert_eq!(
            uses,
            [("ltm rule /Shop/route".to_owned(), "pool", Via::Code)]
        );
    }
}

#[test]
fn nothing_is_proved_unless_the_source_is_whole() {
    for view in [
        load(archive(TEXT), &FOLLOW, false).unwrap(),
        load(rest(Device::new(0)), &FOLLOW, false).unwrap(),
    ] {
        let broken = find(&view, VIRTUAL, "/Shop/checkout_v6");
        let error = broken.link("default-pool").unwrap_err();
        assert_eq!(error.reason, Reason::NotLoaded);
        assert!(!find(&view, POOL, "/Shop/images").users_known());
    }
    // An LTM policy names this pool, but a REST read of these kinds does not
    // include policies. Thus even a full account cannot prove that the pool
    // has no users. An archive gives every object, so it finds the policy.
    let view = load(rest(Device::new(0)), &FOLLOW, true).unwrap();
    let images = find(&view, POOL, "/Shop/images");
    assert_eq!(images.used_by().count(), 0);
    assert!(!images.users_known());
    let view = load(archive(TEXT), &FOLLOW, true).unwrap();
    let images = find(&view, POOL, "/Shop/images");
    let user = images.used_by().next().unwrap();
    assert_eq!(user.object.to_string(), "ltm policy /Shop/paths");
}

#[test]
fn a_device_that_changes_is_read_again() {
    let device = rest(Device::new(2));
    assert!(load(device.clone(), &FOLLOW, true).is_ok());
    assert_eq!(*device.driver().exchange().changes.lock().unwrap(), 0);
    let error = load(rest(Device::new(100)), &FOLLOW, true).unwrap_err();
    assert_eq!(
        (error.class, &*error.code),
        (Class::Stale, "bigip.load.unstable")
    );
    // An archive has no revisions, so one read is enough.
    assert!(load(archive(TEXT), &FOLLOW, true).is_ok());
}

#[test]
fn incomplete_rest_pagination_cannot_prove_absence() {
    struct Incomplete;

    impl HttpExchange for Incomplete {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            let first = request.path.ends_with("%24skip=0");
            let mut page = json!({
                "kind": "tm:ltm:virtual:virtualcollectionstate",
                "items": [],
            });
            if first {
                page["nextLink"] = json!("https://localhost/mgmt/tm/ltm/virtual?$skip=1");
                page["items"] =
                    json!([{"name": "a", "partition": "Common", "fullPath": "/Common/a"}]);
            } else {
                assert!(request.path.ends_with("%24skip=1"), "{}", request.path);
            }
            Ok(HttpReply {
                status: 200,
                headers: vec![],
                body: page.to_string().into_bytes(),
            })
        }
    }

    let problem = read(
        RestCodec::new(Incomplete),
        &Read::kind(VIRTUAL).whole().partial(),
    )
    .unwrap_err();
    assert_eq!(problem.code, "bigip.rest.pages");
    assert_eq!(problem.class, Class::Integrity);
}

#[test]
fn only_known_links_can_be_followed() {
    let read = kinds(&request(&FOLLOW, true)).unwrap();
    let names: Vec<_> = read.iter().map(Kind::as_str).collect();
    assert_eq!(
        names,
        [
            "ltm monitor *",
            "ltm node",
            "ltm pool",
            "ltm rule",
            "ltm virtual"
        ]
    );
    for path in ["pool", "default-pool.member", "rules.x"] {
        let error = kinds(&request(&[path], true)).unwrap_err();
        assert_eq!(error.class, Class::Invalid, "{path}");
    }
    // A destination is a link to its virtual address.
    let read = kinds(&request(&["destination"], true)).unwrap();
    assert!(read.contains(&Kind::new("ltm virtual-address")));
}

#[test]
fn a_vlan_group_follows_vlan_and_tunnel_members_in_archive_and_rest() {
    let text = include_str!("../../../fixtures/objects/vlan-group-members.scf");
    let device = Device {
        collections: BTreeMap::from([
            (
                "net/vlan-group".to_owned(),
                vec![
                    json!({"fullPath": "/Common/paired", "members": ["/Common/application", "/Common/edge"]}),
                    json!({"fullPath": "/Common/tunnel-group", "members": [{"fullPath": "/Common/offline-vxlan"}]}),
                    json!({"fullPath": "/Common/mixed", "members": ["/Common/application", "/Common/offline-vxlan"]}),
                ],
            ),
            (
                "net/vlan".to_owned(),
                vec![
                    json!({"fullPath": "/Common/application", "tag": 230}),
                    json!({"fullPath": "/Common/edge", "tag": 231}),
                ],
            ),
            (
                "net/tunnels/tunnel".to_owned(),
                vec![json!({"fullPath": "/Common/offline-vxlan", "key": 801})],
            ),
        ]),
        changes: Mutex::new(0),
    };
    let read_members = Read::kind("net/vlan-group").follow("members").whole();
    assert_eq!(
        kinds(&read_members).unwrap(),
        ["net/tunnels/tunnel", "net/vlan", "net/vlan-group"]
            .into_iter()
            .map(Kind::new)
            .collect()
    );
    for view in [
        read(archive(text), &read_members).unwrap(),
        read(rest(device), &read_members).unwrap(),
    ] {
        let paired = find(&view, "net/vlan-group", "/Common/paired");
        let application = find(&view, "net/vlan", "/Common/application");
        let edge = find(&view, "net/vlan", "/Common/edge");
        assert_eq!(paired.targets("members").unwrap(), [application, edge]);
        assert_eq!(application.value("tag"), Some(&Value::Integer(230)));
        assert_eq!(edge.value("tag"), Some(&Value::Integer(231)));

        let tunnel_group = find(&view, "net/vlan-group", "/Common/tunnel-group");
        let tunnel = find(&view, "net/tunnels/tunnel", "/Common/offline-vxlan");
        assert_eq!(tunnel_group.targets("members").unwrap(), [tunnel]);
        assert_eq!(tunnel.value("key"), Some(&Value::Integer(801)));
        let mixed = find(&view, "net/vlan-group", "/Common/mixed");
        assert_eq!(mixed.targets("members").unwrap(), [application, tunnel]);
    }
}

#[test]
fn a_node_without_a_monitor_is_the_same_in_an_archive_and_rest() {
    let text = "\
ltm node /Common/off {
    address 192.0.2.1
    monitor none
}
ltm node /Common/standard {
    address 192.0.2.2
}
ltm virtual /Common/v {
    destination /Common/192.0.2.9:80
}
";
    let device = Device {
        collections: BTreeMap::from([
            (
                "ltm/virtual".to_owned(),
                vec![json!({"fullPath": "/Common/v", "destination": "/Common/192.0.2.9:80"})],
            ),
            (
                "ltm/node".to_owned(),
                vec![
                    json!({"fullPath": "/Common/off", "address": "192.0.2.1", "monitor": "/Common/none", "ratio": 1}),
                    json!({"fullPath": "/Common/standard", "address": "192.0.2.2", "monitor": "default", "ratio": 1}),
                ],
            ),
        ]),
        changes: Mutex::new(0),
    };
    let nodes = Read::kind(NODE).whole();
    let text = read(archive(text), &nodes).unwrap();
    let rest = read(rest(device), &nodes).unwrap();
    for name in ["/Common/off", "/Common/standard"] {
        let node = find(&rest, NODE, name);
        assert_eq!(show(node), show(find(&text, NODE, name)));
        assert_eq!(node.targets("monitor").unwrap(), vec![]);
    }
}

#[test]
fn a_host_name_has_no_address_in_an_archive_and_rest() {
    let text = "\
ltm node /Common/web {
    fqdn {
        name web.example
    }
}
ltm pool /Common/web {
    members {
        /Common/web:80 {
            fqdn {
                name web.example
            }
        }
    }
}
";
    let member = json!({"fullPath": "/Common/web:80", "address": "any6"});
    let device = Device {
        collections: BTreeMap::from([
            (
                "ltm/node".to_owned(),
                vec![json!({"fullPath": "/Common/web", "address": "any6"})],
            ),
            (
                "ltm/pool".to_owned(),
                vec![json!({"fullPath": "/Common/web", "membersReference": {"items": [member]}})],
            ),
        ]),
        changes: Mutex::new(0),
    };
    let both = Read::kind(POOL).follow("members.node").whole();
    for view in [
        read(archive(text), &both).unwrap(),
        read(rest(device), &both).unwrap(),
    ] {
        let node = find(&view, NODE, "/Common/web");
        let pool = find(&view, POOL, "/Common/web");
        let member = pool.parts().next().unwrap();
        assert_eq!(node.value("address"), None);
        assert_eq!(member.value("address"), None);
        assert_eq!(destination(member), None);
    }
}

#[test]
fn an_encrypted_archive_opens_with_its_passphrase() {
    let fixtures =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../bigip-archive-rs/fixtures");
    let bytes = |name: &str| -> Arc<dyn bigip_transport::ByteSource> {
        Arc::new(Bytes::new(
            name,
            std::fs::read(fixtures.join(name)).unwrap(),
        ))
    };
    let passphrase = std::fs::read_to_string(fixtures.join("sample.passphrase")).unwrap();
    let virtuals = Read::kind(VIRTUAL).follow("default-pool").whole();
    // The sample has no version file, so only its caller knows that it is a UCS.
    let ucs = |name| ArchiveCodec::new(bytes(name)).format(bigip_driver_archive::Format::Ucs);
    let plain = read(ucs("sample.ucs"), &virtuals).unwrap();
    let encrypted = ucs("sample-encrypted.ucs").passphrase(&passphrase);
    let encrypted = read(encrypted, &virtuals).unwrap();
    assert!(
        plain
            .get(&ObjectRef::new(VIRTUAL, "/Common/vs_web"))
            .is_some()
    );
    assert!(plain.same_facts(&encrypted));
    let wrong = ArchiveCodec::new(bytes("sample-encrypted.ucs")).passphrase("wrong");
    assert!(read(wrong, &virtuals).is_err());
}

/// An archive that counts how often its bytes are read.
struct Counted {
    bytes: Bytes,
    reads: Arc<std::sync::atomic::AtomicUsize>,
}

impl bigip_transport::ByteSource for Counted {
    fn read_all(&self, call: &Call, limit: u64) -> Result<Vec<u8>, bigip_call::Problem> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.bytes.read_all(call, limit)
    }

    fn name(&self) -> &str {
        self.bytes.name()
    }
}

#[test]
fn an_archive_is_opened_one_time_for_all_its_reads() {
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let codec = |text: &str| {
        reads.store(0, std::sync::atomic::Ordering::SeqCst);
        ArchiveCodec::new(Arc::new(Counted {
            bytes: Bytes::new("bigip.conf", text.as_bytes().to_vec()),
            reads: reads.clone(),
        }))
    };
    let count = || reads.load(std::sync::atomic::Ordering::SeqCst);

    let source = Bound::Codec(Arc::new(codec("ltm pool /Common/web { }\n")));
    let read = || bigip_adaptor::load(&Call::new(), "archive", &source, &Read::kind(POOL));
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| assert_eq!(read().unwrap().objects().count(), 1));
        }
    });
    assert_eq!(count(), 1);
    let stopped = Call::new();
    stopped.cancel();
    assert!(bigip_adaptor::load(&stopped, "archive", &source, &Read::kind(POOL)).is_err());

    // A failure is not kept.
    let wrong = codec("not a UCS").format(bigip_driver_archive::Format::Ucs);
    let source = Bound::Codec(Arc::new(wrong));
    let read = || bigip_adaptor::load(&Call::new(), "archive", &source, &Read::kind(POOL));
    assert!(read().is_err() && read().is_err());
    assert_eq!(count(), 2);
}

fn tar_gzip(members: &[(&str, &str)]) -> Vec<u8> {
    use flate2::{Compression, write::GzEncoder};
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    for (path, source) in members {
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o600);
        header.set_size(source.len() as u64);
        header.set_cksum();
        tar.append_data(&mut header, path, source.as_bytes())
            .unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

#[test]
fn a_whole_archive_proves_what_is_missing() {
    use bigip_driver_archive::Format;

    let base = "net vlan /Common/external { }\n";
    let common = "ltm pool /Common/spare { }\nltm pool /Common/used { }\n";
    let tenant =
        "ltm virtual /Tenant/web {\n    pool /Tenant/gone\n    vlans { /Common/external }\n}\n";
    let script = "cli script /Common/drain {\nproc script::run {} { tmsh::modify ltm pool /Common/used }\n}\n";
    let bytes = tar_gzip(&[
        ("config/bigip_base.conf", base),
        ("config/bigip.conf", common),
        ("config/partitions/Tenant/bigip.conf", tenant),
        ("config/bigip_script.conf", script),
    ]);
    // The read is not whole, and it names only virtual servers. A UCS still
    // gives every object of every partition.
    let open = |format| {
        let codec = ArchiveCodec::new(Arc::new(Bytes::new("archive", bytes.clone())));
        load(codec.format(format), &[], false).unwrap()
    };
    let view = open(Format::Ucs);
    let get = |kind: &str, name: &str| view.get(&ObjectRef::new(kind, name)).unwrap();
    let server = get(VIRTUAL, "/Tenant/web");
    assert_eq!(
        server.targets("vlans").unwrap(),
        [get("net vlan", "/Common/external")]
    );
    assert_eq!(
        server.link("default-pool").unwrap_err().reason,
        Reason::NotFound
    );
    // Only the script file names this pool, so this fails if the codec
    // ignores that file.
    assert_eq!(get(POOL, "/Common/used").used_by().count(), 1);
    let mut draft = view.draft();
    draft.delete(get(POOL, "/Common/spare")).unwrap();
    assert_eq!(draft.check(), Ok(()));
    draft.delete(get(POOL, "/Common/used")).unwrap();
    assert!(draft.check().is_err());
    // A QKView can be incomplete, so it does not prove that an object is
    // missing.
    let view = open(Format::Qkview);
    let server = view.get(&ObjectRef::new(VIRTUAL, "/Tenant/web")).unwrap();
    assert_eq!(
        server.link("default-pool").unwrap_err().reason,
        Reason::NotLoaded
    );
}

#[test]
fn tmsh_names_without_the_first_slash_are_full_and_an_interface_has_no_folder() {
    use bigip_adaptor::{ReadPlan, assemble, codec::tmsh::read_text};
    use bigip_object::FieldState;

    let server = ObjectRef::new("ltm/virtual", "/P/web");
    let trunk = ObjectRef::new("net/trunk", "uplink");
    let interface = ObjectRef::new("net/interface", "1.1");
    let pool = ObjectRef::new("gtm/pool/a", "/P/answers");
    let names = vec![
        server.clone(),
        trunk.clone(),
        interface.clone(),
        pool.clone(),
    ];
    let text = "\
ltm virtual P/web {
    pool P/checkout
    rules {
        Common/redirect
    }
}
gtm pool a P/answers {
    members {
        Common/edge:web {
            member-order 0
        }
    }
}
net trunk uplink {
    interfaces {
        1.1
    }
}
net interface 1.1 { }
";
    let plan = ReadPlan {
        names,
        ..ReadPlan::default()
    };
    let batch = read_text(text, "/", &plan, "tmsh");
    assert_eq!(batch.absent, [] as [ObjectRef; 0]);
    let view = assemble("east", batch, &Read::key(server.clone())).unwrap();
    let field = |key: &ObjectRef, name: &str| view.observation(key).unwrap().field(name);
    let names = |name: &str| FieldState::explicit(Value::List(vec![name.into()]));
    assert_eq!(
        field(&server, "default-pool"),
        FieldState::explicit(Value::Text("/P/checkout".into()))
    );
    assert_eq!(field(&server, "rules"), names("/Common/redirect"));
    assert_eq!(field(&trunk, "interfaces"), names("1.1"));
    assert!(view.observation(&interface).is_some());
    let members: Vec<_> = view.observation(&pool).unwrap().parts.values().collect();
    assert_eq!(members[0].key.name.as_deref(), Some("/Common/edge:web"));
}

#[test]
fn an_object_in_no_partition_keeps_its_bare_name() {
    use bigip_adaptor::{ReadPlan, codec::tmsh::read_text};

    let bare = [
        ("auth/partition", "Tenant"),
        ("auth/user", "operator"),
        ("net/interface", "1.1"),
        ("net/trunk", "uplink"),
        ("sys/db", "ui.advisory.enabled"),
        ("sys/disk/logical-disk", "HD1"),
        ("sys/management-ip", "192.0.2.5/24"),
        ("sys/service", "named"),
        ("sys/software/image", "BIGIP-21.1.0.4-0.0.3.iso"),
        ("sys/software/volume", "HD1.2"),
    ];
    let foldered = [
        ("cm/device-group", "failover"),
        ("cm/traffic-group", "traffic-group-1"),
        ("net/route-domain", "0"),
        ("net/vlan", "external"),
    ];
    let stanza = |(kind, name): &(&str, &str)| format!("{} {name} {{ }}\n", kind.replace('/', " "));
    let text: String = bare.iter().chain(&foldered).map(stanza).collect();
    let bare = bare.map(|(kind, name)| ObjectRef::new(kind, name));
    let foldered = foldered.map(|(kind, name)| ObjectRef::new(kind, &format!("/Common/{name}")));
    let plan = ReadPlan {
        names: bare.into_iter().chain(foldered).collect(),
        ..ReadPlan::default()
    };
    for folder in ["/Common", "/Common/"] {
        let batch = read_text(&text, folder, &plan, "tmsh");
        assert!(batch.complete);
        assert_eq!(batch.absent, [] as [ObjectRef; 0], "{folder}");
        assert_eq!(batch.inputs.len(), plan.names.len());
    }
}

#[test]
fn a_provisioned_module_has_one_name_in_an_archive() {
    use bigip_driver_archive::Format;
    use bigip_object::{FieldState, Presence};

    let base = "sys provision ltm {\n    level nominal\n}\nsys provision asm { }\n";
    let bytes = tar_gzip(&[("config/bigip_base.conf", base)]);
    let codec = || {
        let source = Arc::new(Bytes::new("archive", bytes.clone()));
        Bound::Codec(Arc::new(ArchiveCodec::new(source).format(Format::Ucs)))
    };
    let key = |name: &str| ObjectRef::new("sys/provision", name);
    let load = |read: &Read| bigip_adaptor::load(&Call::new(), "edge", &codec(), read);

    let view = load(&Read::kind("sys/provision")).unwrap();
    let names: Vec<_> = view.observations().keys().cloned().collect();
    assert_eq!(names, [key("asm"), key("ltm")]);

    // The old form gives the same module, under the name of the request.
    for names in [vec!["ltm"], vec!["/ltm"], vec!["/ltm", "ltm"]] {
        let view = load(&Read::keys(names.iter().map(|name| key(name)))).unwrap();
        assert_eq!(view.observations().len(), names.len());
        for name in names {
            let module = view.observation(&key(name)).unwrap();
            assert_eq!(module.presence, Presence::Present, "{name}");
            assert_eq!(
                module.fields["level"],
                FieldState::explicit(Value::Text("nominal".into()))
            );
        }
    }
    let view = load(&Read::key(key("/gtm"))).unwrap();
    assert_eq!(
        view.observation(&key("/gtm")).unwrap().presence,
        Presence::Absent
    );
    for name in ["/Common/ltm", "Common/ltm", "//ltm", "/", ""] {
        let refused = load(&Read::key(key(name))).unwrap_err();
        assert_eq!(refused.code, "bigip.key.invalid", "{name}");
    }
}

/// The text of `list security firewall policy ... all-properties` on
/// 21.1.0.4 (LAB-84).
const FIREWALL_POLICY: &str = "\
security firewall policy /P/x {
    app-service none
    description none
    partition P
    rules {
        r1 {
            action accept
            app-service none
            classification-policy none
            description none
            ip-protocol tcp
            irule none
            irule-sample-rate 1
            log no
            protocol-inspection-profile none
            rule-list none
            rule-number none
            schedule none
            service-policy none
            status enabled
            uuid none
            virtual-server none
            destination {
                address-lists none
                addresses none
                fqdns none
                geo none
                ipi-category none
                port-lists none
                ports {
                    https {
                        app-service none
                        description none
                    }
                }
                zones none
            }
            icmp none
            source {
                address-lists {
                    /P/al
                }
                addresses {
                    192.0.2.1 {
                        app-service none
                        description none
                    }
                    198.51.100.0/24 {
                        app-service none
                        description none
                    }
                }
                fqdns none
                geo none
                identity {
                    subscriber-groups none
                    subscribers none
                    user-groups none
                    user-lists none
                    users none
                }
                ipi-category none
                port-lists none
                ports {
                    1024-2048 {
                        app-service none
                        description none
                    }
                }
                vlans {
                    external
                }
                zones none
            }
        }
        r2 {
            action drop
            app-service none
            classification-policy none
            description none
            ip-protocol any
            irule none
            irule-sample-rate 1
            log no
            protocol-inspection-profile none
            rule-list none
            rule-number none
            schedule none
            service-policy none
            status enabled
            uuid none
            virtual-server none
            destination {
                address-lists none
                addresses none
                fqdns none
                geo none
                ipi-category none
                port-lists none
                ports none
                zones none
            }
            icmp none
            source {
                address-lists none
                addresses none
                fqdns none
                geo none
                identity {
                    subscriber-groups none
                    subscribers none
                    user-groups none
                    user-lists none
                    users none
                }
                ipi-category none
                port-lists none
                ports none
                vlans none
                zones none
            }
        }
    }
}
";

#[test]
fn a_firewall_rule_from_text_has_the_address_lists_of_its_source() {
    use bigip_adaptor::ReadPlan;
    use bigip_adaptor::codec::tmsh::read_text;

    let plan = ReadPlan {
        names: vec![ObjectRef::new("security/firewall/policy", "/P/x")],
        ..ReadPlan::default()
    };
    let batch = read_text(FIREWALL_POLICY, "/", &plan, "tmsh");
    let rules: Vec<_> = batch.inputs[0]
        .input
        .parts
        .iter()
        .map(|rule| (rule.name.as_deref(), &*rule.lists["source-address-lists"]))
        .collect();
    let list: Box<str> = "/P/al".into();
    assert_eq!(rules, [(Some("r1"), &[list][..]), (Some("r2"), &[][..])]);
}

/// Answers with the one object of `sys dns`, over both carriers.
struct Single(Json);

impl HttpExchange for Single {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let (path, _) = request.path.split_once('?').unwrap();
        assert_eq!(path, "/mgmt/tm/sys/dns");
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: self.0.to_string().into_bytes(),
        })
    }
}

impl TmshCarrier for Single {
    fn run(&self, _call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let command = request.command.as_deref().unwrap_or_default();
        let list = [
            "cd / ; list sys dns all-properties",
            "cd / ; list sys dns recursive all-properties",
        ];
        let stdout = if list.contains(&command) {
            "sys dns {\n    description none\n    include none\n    name-servers { 192.0.2.53 }\n    number-of-dots 2\n}\n"
        } else {
            ""
        };
        Ok(TmshReply {
            stdout: stdout.into(),
            stderr: String::new(),
            exit: Some(0),
        })
    }
}

#[test]
fn a_kind_without_a_name_loads_by_its_kind_and_by_its_key() {
    let reply = json!({"kind": "tm:sys:dns:dnsstate",
        "selfLink": "https://localhost/mgmt/tm/sys/dns?ver=21.1.0",
        "nameServers": ["192.0.2.53"], "numberOfDots": 2});
    let key = ObjectRef::new("sys/dns", "");
    let both = Read {
        kinds: [Kind::new("sys/dns")].into(),
        ..Read::key(key.clone())
    };
    let sources = [
        (
            "rest",
            Bound::Codec(Arc::new(RestCodec::new(Single(reply.clone())))),
        ),
        (
            "tmsh",
            Bound::Codec(Arc::new(TmshCodec::new(Single(reply)))),
        ),
    ];
    for (driver, source) in &sources {
        for read in [Read::kind("sys/dns"), Read::key(key.clone()), both.clone()] {
            let view = bigip_adaptor::load(&Call::new(), "east-a", source, &read).unwrap();
            assert_eq!(view.observations().len(), 1, "{driver}");
            let dns = view.observation(&key).expect(driver);
            assert_eq!(
                dns.field("number-of-dots").value(),
                Some(&Value::Integer(2)),
                "{driver} {dns:#?}"
            );
            let servers = format!("{:?}", dns.field("name-servers"));
            assert!(servers.contains("192.0.2.53"), "{driver}: {servers}");

            // The key of the object, which has no name, also names it in an edit.
            let object = view.objects().next().unwrap();
            assert_eq!(object.reference().name, None, "{driver}");
            assert!(object.observation().is_some(), "{driver}");
            let edit = Edit::Set {
                key: object.reference().clone(),
                path: FieldPath::new(["number-of-dots"]),
                value: Value::Integer(3),
            };
            let plan = bigip_planner::plan(view.observations(), &[edit]);
            assert!(plan.requirements.is_empty(), "{driver}: {plan:?}");
            assert_eq!(plan.operations.len(), 1, "{driver}: {plan:?}");
        }
    }
    // A named object without its name is still refused.
    let broken = Single(json!({"kind": "tm:sys:dns:dnscollectionstate", "items": [{"a": 1}]}));
    let source = Bound::Codec(Arc::new(RestCodec::new(broken)));
    let failed = bigip_adaptor::load(&Call::new(), "east-a", &source, &Read::kind("sys/dns"));
    assert_eq!(failed.unwrap_err().class, Class::Invalid);
}

/// The reply of a device to the list of one kind.
struct List(&'static str, Json);

impl HttpExchange for List {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let (path, _) = request.path.split_once('?').unwrap();
        assert_eq!(path, format!("/mgmt/tm/{}", self.0));
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: self.1.to_string().into_bytes(),
        })
    }
}

/// WB-083: the services beside tmsh give a list another type than its path.
#[test]
fn a_list_loads_when_its_type_does_not_follow_from_its_path() {
    let names = |kind: &'static str, native: &str, more: Json| -> Result<Vec<String>, Problem> {
        let link = format!("https://localhost/mgmt/tm/{kind}?ver=21.1.0");
        let mut reply = json!({"kind": native, "selfLink": link});
        let fields = reply.as_object_mut().unwrap();
        fields.extend(more.as_object().unwrap().clone());
        fields.retain(|_, value| !value.is_null());
        let source = Bound::Codec(Arc::new(RestCodec::new(List(kind, reply))));
        let view = bigip_adaptor::load(&Call::new(), "east", &source, &Read::kind(kind))?;
        let keys = view.observations().keys();
        Ok(keys
            .map(|key| key.name.as_deref().unwrap_or_default().to_owned())
            .collect())
    };
    let empty = || json!({"items": [], "totalItems": 0});
    let discover = "access/addressspace/discover";
    let of_discover = "tm:access:addressspace:discover:addressspacediscovercollectionstate";
    let tasks = "task/cli/script";
    let of_tasks = "tm:taskcollectionstate";
    let types = "asm/attack-types";
    let of_types = "tm:asm:attack-types:attack-typecollectionstate";
    let item = |name: Json| json!({"id": "x1", "name": name, "selfLink": "https://localhost/x"});

    assert_eq!(names(discover, of_discover, empty()), Ok(vec![]));
    assert_eq!(names(discover, of_discover, json!({})), Ok(vec![]));
    assert_eq!(
        names(tasks, of_tasks, json!({"items": [], "allowedTasks": []})),
        Ok(vec![])
    );
    let untyped = json!({"kind": null, "selfLink": null, "items": [], "generation": 0});
    assert_eq!(names("cloud/services/iapp", "", untyped), Ok(vec![]));
    let two = json!({"items": [item("one".into()), item("two".into())]});
    assert_eq!(
        names(types, of_types, two),
        Ok(vec!["one".into(), "two".into()])
    );

    let refusal = |kind, native, more| {
        let problem = names(kind, native, more).unwrap_err();
        (problem.code.clone(), problem.class)
    };
    let no_list = ("bigip.load.no-list".to_owned(), Class::Unsupported);
    let runtime = ("bigip.load.runtime".to_owned(), Class::Unsupported);
    let broken = ("bigip.rest.reply".to_owned(), Class::Invalid);
    // Two objects with one name, or an object with none.
    let same = json!({"items": [item("one".into()), item("one".into())]});
    assert_eq!(refusal(types, of_types, same), no_list);
    assert_eq!(
        refusal(types, of_types, json!({"items": [item(Json::Null)]})),
        no_list
    );
    let group = json!({"items": [{"reference": {"link": "https://localhost/mgmt/tm/ltm/pool"}}]});
    assert_eq!(refusal("ltm", "tm:ltm:ltmcollectionstate", group), no_list);

    assert_eq!(
        refusal("sys/cpu", "tm:sys:cpu:cpucollectionstats", json!({})),
        runtime
    );
    let entries = json!({"entries": {"https://localhost/mgmt/tm/cli/version/0": {}}});
    assert_eq!(
        refusal("cli/version", "tm:cli:version:versionstats", entries),
        runtime
    );

    // The list of another kind, and a reply that only links to other lists.
    let other = json!({"selfLink": "https://localhost/mgmt/tm/asm/sections", "items": []});
    assert_eq!(refusal(types, of_types, other), broken);
    let links = json!({"violationReference": {"link": "https://localhost/x"}});
    assert_eq!(refusal(types, of_types, links), broken);
}

/// It only links to its lists, and each of those is a kind.
#[test]
fn the_blocking_settings_of_a_waf_policy_are_no_kind() {
    let refused = kinds(&Read::kind("asm/policies/blocking-settings")).unwrap_err();
    assert_eq!(refused.code, "bigip.load.unknown");
}

/// A device where some kinds take `recursive` as the name of an object.
struct NoRecursion;

impl TmshCarrier for NoRecursion {
    fn run(&self, _call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let command = request.command.as_deref().unwrap_or_default();
        let answer = match command {
            "cd /; list sys folder recursive one-line" => {
                "sys folder / { }\nsys folder T/App { }\n"
            }
            "cd /; list ltm data-group internal */* all-properties" => {
                "ltm data-group internal Common/hosts {\n    records {\n        a { data 1 }\n    }\n    type string\n}\n"
            }
            "cd /; list ltm data-group internal */*/* all-properties" => {
                "ltm data-group internal T/App/ports {\n    records none\n    type integer\n}\n"
            }
            "cd /; list sys provision all-properties" => {
                "sys provision asm {\n    level none\n}\nsys provision ltm {\n    level nominal\n}\n"
            }
            "cd /Common; list net stp all-properties" => "net stp cist {\n    priority 61440\n}\n",
            _ if command.contains('*') || command.contains(" recursive ") => {
                return Ok(TmshReply {
                    stderr: "01020036:3: The requested object (/recursive) was not found.".into(),
                    exit: Some(1),
                    ..TmshReply::default()
                });
            }
            _ => "",
        };
        Ok(TmshReply {
            stdout: answer.into(),
            exit: Some(0),
            ..TmshReply::default()
        })
    }
}

#[test]
fn a_kind_that_refuses_recursive_loads_with_the_names_of_its_objects() {
    let source = Bound::Codec(Arc::new(TmshCodec::new(NoRecursion)));
    for (kind, names) in [
        (
            "ltm/data-group/internal",
            &["/Common/hosts", "/T/App/ports"][..],
        ),
        ("sys/provision", &["asm", "ltm"]),
        ("net/stp", &["/Common/cist"]),
        ("cm/cert", &[]),
    ] {
        let view = bigip_adaptor::load(&Call::new(), "east", &source, &Read::kind(kind)).unwrap();
        let mut found: Vec<_> = view
            .observations()
            .keys()
            .map(|key| key.name.as_deref().unwrap().to_owned())
            .collect();
        found.sort();
        assert_eq!(found, names, "{kind}");
    }
}

#[test]
fn a_refusal_tells_a_wrong_field_name_from_a_field_that_was_not_read() {
    use bigip_planner::{Edit, FieldPath};

    let sources = [
        load(RestCodec::new(Device::new(0)), &["default-pool"], false).unwrap(),
        load(TmshCodec::new(Shell), &["default-pool"], false).unwrap(),
    ];
    for view in &sources {
        let baselines = view.observations();
        let key = |kind: &str| baselines.keys().find(|key| key.kind.is(&Kind::new(kind)));
        let refusal = |kind: &str, field: &str| {
            let edit = Edit::Set {
                key: key(kind).unwrap().clone(),
                path: FieldPath::new([field]),
                value: "/P/other".into(),
            };
            let preview = bigip_adaptor::appliance::preview(baselines, &[edit], None);
            let blocker = preview.blockers.into_iter().next();
            blocker.map(|problem| (problem.code, problem.message))
        };
        assert_eq!(refusal(VIRTUAL, "default-pool"), None);
        for (kind, given, right) in [
            (VIRTUAL, "pool", "default-pool"),
            (POOL, "loadBalancingMode", "load-balancing-mode"),
        ] {
            let (code, message) = refusal(kind, given).unwrap();
            assert_eq!(code, "bigip.preview.path", "{message}");
            assert!(message.ends_with(&format!(" {right}")), "{message}");
        }
        let (code, message) = refusal(VIRTUAL, "defualt-pool").unwrap();
        assert_eq!(code, "bigip.preview.incomplete-baseline");
        assert!(
            message.contains("the catalogue has no field defualt-pool of ltm/virtual"),
            "{message}"
        );
    }
}

/// A device whose profiles are one HTTP profile and two caches. A list of the
/// objects in a cache needs the name of the cache.
struct Caches;

impl HttpExchange for Caches {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let path = request.path.split('?').next().unwrap();
        let link = |kind| {
            let link = format!("https://localhost/mgmt/tm/ltm/profile/{kind}?ver=21.1.0");
            json!({"reference": {"link": link}})
        };
        let (status, body) = match path {
            "/mgmt/tm/ltm/profile" => (
                200,
                json!({"items": (["http", "ramcache", "wa-cache"].map(link))}),
            ),
            "/mgmt/tm/ltm/profile/http" => (
                200,
                json!({
                    "kind": "tm:ltm:profile:http:httpcollectionstate",
                    "totalItems": 1,
                    "items": [{"name": "web", "partition": "P", "fullPath": "/P/web"}],
                }),
            ),
            _ => (
                400,
                json!({"code": 400, "message": "enter ramcache identifier"}),
            ),
        };
        Ok(HttpReply {
            status,
            headers: vec![],
            body: body.to_string().into_bytes(),
        })
    }
}

#[test]
fn a_kind_with_records_of_the_running_system_is_not_configuration() {
    for kind in [
        "ltm/persistence/persist-records",
        "ltm/profile/ramcache",
        "ltm/profile/wa-cache",
        "sys/clock",
        "sys/connection",
        "sys/console",
    ] {
        let refused = kinds(&Read::kind(kind)).unwrap_err();
        assert_eq!(refused.code, "bigip.load.runtime", "{kind}");
        assert_eq!(refused.class, Class::Unsupported);
        let key = ObjectRef::new(kind, "");
        let edit = Edit::Set {
            key: key.clone(),
            path: FieldPath::new(["idle-timeout"]),
            value: 300.into(),
        };
        let preview = preview(&BTreeMap::new(), &[edit], None);
        assert_eq!(preview.blockers[0].code, "bigip.load.runtime", "{kind}");
    }
    let plan = ReadPlan {
        kinds: [Kind::new("ltm profile *")].into(),
        ..ReadPlan::default()
    };
    let batch = RestCodec::new(Caches).read(&Call::new(), &plan).unwrap();
    let names: Vec<_> = batch
        .inputs
        .iter()
        .map(|native| native.input.name.as_deref())
        .collect();
    assert_eq!(names, [Some("/P/web")]);
}

#[test]
fn a_cache_over_a_real_codec_gives_the_view_of_the_codec() {
    use bigip_adaptor::{CacheOptions, Cached, Changes};
    use std::time::Duration;

    // The device over REST changes during the first read.
    let sources: [(&str, Arc<dyn Source>, View); 2] = [
        (
            "rest",
            Arc::new(rest(Device::new(1))),
            load(rest(Device::new(0)), &FOLLOW, true).unwrap(),
        ),
        (
            "tmsh",
            Arc::new(TmshCodec::new(Shell)),
            load(TmshCodec::new(Shell), &FOLLOW, true).unwrap(),
        ),
    ];
    let load = |bound: &Bound, read: &Read| {
        bigip_adaptor::load_kept(&Call::new(), "east", bound, read, Duration::MAX).unwrap()
    };
    for (name, source, want) in sources {
        let options = CacheOptions::new(Duration::from_secs(600));
        let cache = Cached::new(source, options, &Changes::default());
        let bound = Bound::Codec(Arc::new(cache.clone()));
        for round in 0..2 {
            let misses = cache.status().misses;
            let view = load(&bound, &request(&FOLLOW, true));
            assert_eq!(view.observations(), want.observations(), "{name}");
            assert_eq!(cache.status().misses == misses, round == 1, "{name}");
        }
        // One object of a kind that the cache has costs no exchange.
        let misses = cache.status().misses;
        let mut keys = want.observations().keys();
        let key = keys.find(|k| k.kind == Kind::new(POOL)).unwrap().clone();
        let one = load(&bound, &Read::key(key.clone()));
        assert_eq!(one.observation(&key), want.observation(&key), "{name}");
        assert_eq!(cache.status().misses, misses, "{name}");
    }
}
