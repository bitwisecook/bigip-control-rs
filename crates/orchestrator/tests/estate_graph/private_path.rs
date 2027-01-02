// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_orchestrator::estate::{
    private_path::{Consumer, Directory, PrivatePathError, Requirement, Trace, Writer},
    topology::backend_identity,
};
use serde_json::json;

use super::{
    Address, BTreeMap, DeviceDisposition, Document, DocumentRole, ListenerKind, MemberIdentity,
    Population, Projection, ProjectionError, Time, Value, docs, population, qualify, read_stream,
    snapshots,
};
use crate::digest;

fn assignment(assignments: &[Document]) -> &Document {
    assignments
        .iter()
        .find(|doc| doc.value()["id"] == "shop-four-tier" && doc.value()["revision"] == "9")
        .unwrap()
}

fn parse(role: DocumentRole, value: &Value) -> Document {
    read_stream("private-path-variant", &value.to_string(), &[role])
        .unwrap()
        .remove(0)
}

#[test]
fn a_floating_handoff_remains_one_authority_socket_across_writer_changes() {
    let (estates, workloads, assignments) = docs();
    let snapshots = snapshots();
    let request = assignment(&assignments);
    let mut population = population(&snapshots[6]);
    let member = MemberIdentity {
        name: "east-l7-1-receiver".into(),
        physical_id: "vm-east-l7-1-receiver".into(),
        incarnation: "1".into(),
        failure_domain: "receiver-rack".into(),
    };
    population.identity = digest("floating-handoff-population-1");
    let target = &mut population.authorities.get_mut("east-l7-1").unwrap().stamp;
    target.layout.members.insert(member.name.clone());
    target.physical.insert(member.clone());
    let render = |population: &Population| {
        let selected = qualify(request, &snapshots[7], population);
        Projection::render(&estates[3], &workloads[2], request, population, &selected).unwrap()
    };
    let original = render(&population);
    let handoff = |projection: &Projection| {
        projection
            .listeners
            .values()
            .filter(|listener| {
                listener.key.authority == "east-l7-1" && listener.key.kind == ListenerKind::Handoff
            })
            .map(|listener| (listener.key.clone(), listener.address.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    let sockets = handoff(&original);
    let names = sockets
        .keys()
        .map(|key| key.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["redirect", "web"]);
    assert!(sockets.values().all(|address| matches!(address, Address::Floating { authority, generation: 19 } if authority == "east-l7-1")));
    assert_eq!(
        original.devices[&member.physical_id].disposition,
        DeviceDisposition::Receiver
    );
    population.identity = digest("floating-handoff-population-2");
    let target = &mut population.authorities.get_mut("east-l7-1").unwrap().stamp;
    target.layout.writer.clone_from(&member.name);
    target.writer_epoch += 1;
    let changed = render(&population);
    assert_eq!(handoff(&changed), sockets);
    assert_eq!(
        changed.devices[&member.physical_id].disposition,
        DeviceDisposition::Writer
    );
    assert_ne!(original.material, changed.material);
}

struct Scenario {
    requirement: Requirement,
    reading: Directory,
    traces: BTreeMap<String, Trace>,
}

fn scenario(population: &Population, request: &Document, workload: &Document) -> Scenario {
    let backend = backend_identity(workload, "postgres-writer").unwrap();
    let writer = Writer {
        identity: "east-store-primary".into(),
        site: "east".into(),
        address_space: "east-db".into(),
        endpoint: "10.42.3.11:5432".parse().unwrap(),
        fence_epoch: 21,
        writable: true,
        fence_proof: digest("writer-fence-21"),
    };
    let mut requirement = Requirement {
        assignment: request.digest(),
        population: population.identity,
        backend,
        directory: digest("directory@4"),
        port: 5432,
        consumers: BTreeMap::new(),
        private_spaces: [(
            "east".into(),
            [("east-db".into(), vec!["10.42.3.0/24".parse().unwrap()])].into(),
        )]
        .into(),
    };
    let mut traces = BTreeMap::new();
    for (site, range, ip) in [
        ("east", "10.42.7.0/24", "10.42.7.5"),
        ("west", "10.43.7.0/24", "10.43.7.5"),
    ] {
        let authority = format!("{site}-services");
        let stamp = &population.authorities[&authority].stamp;
        let consumer = Consumer {
            site: site.into(),
            generation: stamp.target_generation,
            writer_epoch: stamp.writer_epoch,
            source_space: format!("{site}-origins"),
            translated_sources: vec![range.parse().unwrap()],
            network_owner: digest("private-transit-owner"),
            max_rtt_micros: 5_000,
        };
        let source = ip.parse().unwrap();
        traces.insert(
            authority.clone(),
            Trace {
                assignment: requirement.assignment,
                population: requirement.population,
                consumer: consumer.clone(),
                source,
                destination: writer.endpoint,
                destination_space: writer.address_space.clone(),
                return_destination: source,
                return_authority: authority.clone(),
                private_forward: true,
                private_return: true,
                rtt_micros: 3_900,
                fence_epoch: writer.fence_epoch,
                proof: digest(site),
                expires: Time(20),
            },
        );
        requirement.consumers.insert(authority, consumer);
    }
    let reading = Directory {
        binding: requirement.directory,
        backend,
        complete: true,
        expires: Time(30),
        writers: vec![writer],
    };
    Scenario {
        requirement,
        reading,
        traces,
    }
}

#[test]
fn a_global_postgres_writer_requires_qualified_private_return_paths_from_both_sites() {
    let (estates, workloads, assignments) = docs();
    let snapshots = snapshots();
    let population = population(&snapshots[6]);
    let mut variant = workloads[2].value().clone();
    variant["revision"] = json!("4");
    let backend = &mut variant["spec"]["backends"]["postgres-writer"];
    backend["cardinalityScope"] = json!("per-deployment");
    backend["dataOwnership"] = json!("single-fenced-writer");
    backend["remotePath"] = json!("verified-private-only");
    let workload = parse(DocumentRole::Definition, &variant);
    let mut request = assignment(&assignments).value().clone();
    request["revision"] = json!("10");
    request["definition"]["revision"] = json!("4");
    let request = parse(DocumentRole::Assignment, &request);
    let selection = qualify(&request, &snapshots[7], &population);
    assert!(
        matches!(Projection::render(&estates[3], &workload, &request, &population, &selection), Err(ProjectionError::Target(path)) if path.ends_with("/private-path"))
    );
    let Scenario {
        requirement,
        mut reading,
        mut traces,
    } = scenario(&population, &request, &workload);
    let west = traces["west-services"].clone();
    traces.get_mut("west-services").unwrap().return_authority = "east-services".into();
    assert!(
        matches!(requirement.verify(&reading, &traces, Time(12)), Err(PrivatePathError::Path(authority)) if authority == "west-services")
    );
    traces.insert("west-services".into(), west);
    let qualified = requirement.verify(&reading, &traces, Time(12)).unwrap();
    let qualified = [("postgres-writer".into(), qualified)].into();
    let render = |now| {
        Projection::render_with_private_paths(
            &estates[3],
            &workload,
            &request,
            &population,
            &selection,
            &qualified,
            now,
        )
    };
    let current = render(Time(12)).unwrap();
    let private = current
        .listeners
        .values()
        .filter_map(|listener| listener.private_backend.as_ref())
        .collect::<Vec<_>>();
    assert_eq!(private.len(), 2);
    assert_eq!(
        private[0].writer.endpoint,
        "10.42.3.11:5432".parse().unwrap()
    );
    assert_eq!(private[0].writer, private[1].writer);
    assert_ne!(private[0].egress_proof, private[1].egress_proof);
    assert!(render(Time(20)).is_err());
    reading.writers[0].fence_epoch += 1;
    assert!(requirement.verify(&reading, &traces, Time(12)).is_err());
    reading.writers[0].writable = false;
    assert!(matches!(
        requirement.verify(&reading, &traces, Time(12)),
        Err(PrivatePathError::Writer)
    ));
}
