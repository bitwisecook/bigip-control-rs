# SPDX-License-Identifier: MIT

"""Deploy a typed checkout topology in an isolated estate.

The topology has a pool and a virtual server on an LTM device, and a DNS name on a DNS
device. The program uses a simulated target, so it changes no BIG-IP system.

    python typed_deploy.py --scf checkout.scf

To inspect preview, apply and rollback using only the in-memory fixture, run:

    python typed_deploy.py --explain

To show why the driver-backed preview needs an observation for each authority, run:

    python typed_deploy.py --scf checkout.scf --preview-drivers

To preview a typed manifest that includes a monitor and an iRule, run:

    python typed_deploy.py --manifest-types
"""

import argparse
from collections.abc import Sequence
from dataclasses import replace

from bigip_control import Adaptor, ArchiveDriver, Connection, Endpoint, estate
from bigip_control.estate import Observation, ObservationState
from bigip_control.model import ObjectId, ltm, parse_monitor_policy

def explain_fixture(manifest, target: estate.FixtureBackend):
    deployment = estate.Estate(manifest, target)
    # The preview has all the changes in their order. The last one publishes the application in
    # DNS.
    preview: estate.EstatePreview = deployment.preview()
    raw_steps: list[estate.PreviewStep] = estate.preview(manifest, observed=target.observed)
    assert [step.action for step in preview.steps] == [step["action"] for step in raw_steps]
    publication: estate.PlannedChange = preview.steps[-1]
    assert publication.activation and publication.id == manifest.publication and not preview.diagnostics
    print(f"Preview: {len(preview.steps)} ordered changes; last {publication.id.kind}")

    # Check the blockers first, and then deploy. The fixture makes each object in memory.
    check: estate.DeploymentCheck = deployment.check()
    assert check.ready and not check.blockers
    applied: estate.RehearsalResult = deployment.deploy()
    assert applied.mode == "complete" and len(applied.writes) == len(preview.steps)
    assert all(item.observation.state is ObservationState.PRESENT for item in applied.observed)
    assert all(item.observation.state is ObservationState.VERSIONED_ABSENT for item in target.observed)
    print(f"Deploy: {applied.mode}; {len(applied.writes)} writes")

    # This target knows nothing about the objects. The library then sends no write.
    missing = estate.FixtureBackend()
    blocked = estate.check_deployment(manifest, missing)
    assert not blocked.ready
    blocker: estate.DeploymentBlocker = blocked.blockers[0]
    assert blocker.id == preview.steps[0].id and blocker.reason == "object is outside the fixture"
    refused = estate.deploy(manifest, missing)
    assert refused.failure and not refused.writes and not refused.pending
    print(f"Blocked: {len(blocked.blockers)} missing observations; zero writes")

    # Do the deployment again, and take it back at the end.
    rollback = estate.rehearse(manifest, observed=target.observed, rollback_after_apply=True)
    restored: list[estate.FixtureWrite] = [write for write in rollback.writes if write.restoring]
    assert rollback.mode == "rolled_back" and not rollback.pending
    assert [write.object for write in restored] == [step.id for step in reversed(preview.steps)]
    assert all(write.applied for write in restored)
    print(f"Rollback: {len(restored)} reverse writes; {len(rollback.pending)} pending")


def read_archive_preview(manifest, scf_path):
    driver: estate.ConnectedDriver = ArchiveDriver(Connection.file(scf_path))
    drivers = {"east": driver}
    raw: estate.ConnectedPreview = estate.preview_with_drivers(manifest, connections=drivers)
    deployment = estate.Estate(manifest, drivers)
    preview = deployment.preview()
    assert [step.action for step in preview.steps] == [step["action"] for step in raw["steps"]]
    print(f"Preview: {len(preview.steps)} planned objects; publication {preview.steps[-1].action}")

    diagnostics: tuple[estate.ReadDiagnostic, ...] = preview.diagnostics
    assert len(diagnostics) == 3
    assert all(item.id.authority == "dns" and item.classification == "unsupported" for item in diagnostics)
    diagnostic = diagnostics[0]
    assert diagnostic.code == "bigip.read.failed" and diagnostic.delivery == "not-sent"
    print(f"Read diagnostics: {len(diagnostics)} for {diagnostic.id.authority}; {diagnostic.code}, {diagnostic.delivery}")

    try:
        deployment.check()
    except TypeError as error:
        assert "FixtureBackend" in str(error)
        print("Check refused: requires FixtureBackend")
    else:
        raise AssertionError("Expected the fixture-only check to refuse a driver target")


def build_checkout(backend, listener, destination, members: Sequence[Endpoint | estate.PoolMemberSpec]):
    member = ObjectId.from_path("dns", "gtm/server/virtual-servers", "/Common/checkout-east")
    dns_pool = ObjectId.from_path("dns", "gtm/pool/a", "/Common/checkout-a")
    wide_ip = ObjectId.from_path("dns", "gtm/wideip/a", "/Common/checkout.example.net")
    return estate.Manifest(
        application="checkout",
        revision="r1",
        authorities={
            "east": estate.Authority("ltm", "east-a", ("east-a",)),
            "dns": estate.Authority("dns", "dns-a", ("dns-a",)),
        },
        sites=[estate.ServingPath("east", listener, member)],
        publication=wide_ip,
        objects=[
            estate.DesiredObject(backend, estate.PoolConfiguration(members=members)),
            estate.DesiredObject(listener, estate.ListenerConfiguration(destination=destination, pool=backend), (backend,)),
            estate.DesiredObject(member, estate.ListenerConfiguration(destination=destination), (listener,)),
            estate.DesiredObject(dns_pool, estate.DNSConfiguration(record_type="A"), (member,)),
            estate.DesiredObject(wide_ip, estate.DNSConfiguration(record_type="A"), (dns_pool,)),
        ],
    )


def add_fixture_inputs(manifest):
    pool = next(item for item in manifest.objects if item.id.kind == "ltm/pool")
    listener = next(item for item in manifest.objects if item.id.kind == "ltm/virtual")
    monitor_id = ObjectId.from_path("east", "ltm/monitor/tcp", "/Common/checkout-monitor")
    rule_id = ObjectId.from_path("east", "ltm/rule", "/Common/checkout-rule")
    monitor_config: estate.Configuration = estate.MonitorConfiguration(interval=5, timeout=16)
    rule_config = estate.RuleConfiguration(source="when CLIENT_ACCEPTED { return }")
    monitor = estate.DesiredObject(monitor_id, monitor_config)
    rule = estate.DesiredObject(rule_id, rule_config)

    assert isinstance(pool.desired, estate.PoolConfiguration)
    assert isinstance(listener.desired, estate.ListenerConfiguration)
    policy = parse_monitor_policy("/Common/checkout-monitor")
    pool = replace(pool, desired=replace(pool.desired, monitor_policy=policy), requires=(monitor_id,))
    listener = replace(listener, desired=replace(listener.desired, rules=(rule_id,)), requires=(*listener.requires, rule_id))
    others = [item for item in manifest.objects if item.id not in (pool.id, listener.id)]
    return replace(manifest, objects=(monitor, rule, pool, listener, *others))


def inspect_manifest_types(manifest):
    extended = add_fixture_inputs(manifest)
    manifest_input: estate.ManifestInput = extended
    observations = [
        estate.ObservedObject(obj.id, Observation(ObservationState.VERSIONED_ABSENT, "fixture-baseline"))
        for obj in extended.objects
    ]
    fixture = estate.Estate(manifest_input, estate.FixtureBackend(observations))
    preview = fixture.preview()
    assert len(preview.steps) == 7 and all(step.action == "create" for step in preview.steps)
    by_kind = {step.id.kind: step for step in preview.steps}
    assert by_kind["ltm/monitor/tcp"].id in by_kind["ltm/pool"].requires
    assert by_kind["ltm/rule"].id in by_kind["ltm/virtual"].requires
    assert preview.steps[-1].id == extended.publication and preview.steps[-1].activation
    print(f"Manifest: {len(extended.authorities)} authorities, {len(extended.objects)} objects")
    print("Preview: monitor before pool, rule before listener, DNS publication last")
    assert fixture.check().ready

    monitor = next(item for item in extended.objects if item.id.kind == "ltm/monitor/tcp")
    rule = next(item for item in extended.objects if item.id.kind == "ltm/rule")
    try:
        estate.DesiredObject(monitor.id, rule.desired)
    except ValueError as error:
        assert "does not describe ltm/monitor/tcp" in str(error)
        print("Validation: mismatched typed configuration refused")
    else:
        raise AssertionError("Expected the fixture manifest to refuse an iRule configuration for a monitor")


parser = argparse.ArgumentParser(description="Deploy a typed checkout topology")
parser.add_argument("--scf", help="Use an SCF snapshot to supply the desired LTM destination and pool")
modes = parser.add_mutually_exclusive_group()
modes.add_argument("--explain", action="store_true", help="Show the fixture preview, refusal and rollback")
modes.add_argument("--preview-drivers", action="store_true", help="Show the driver preview and read diagnostics")
modes.add_argument("--manifest-types", action="store_true", help="Preview a manifest with typed monitor and iRule dependencies")
args = parser.parse_args()
if args.preview_drivers and not args.scf:
    parser.error("--preview-drivers requires --scf")

# Give each object an identity: the device, the kind and the full path.
# Name the objects of the application on the "east" device.
backend = ObjectId.from_path("east", "ltm/pool", "/Common/checkout-backend")
listener = ObjectId.from_path("east", "ltm/virtual", "/Common/checkout")
# Without --scf, use this address for clients, and this pool member.
destination = Endpoint.parse("192.0.2.10:443")
members = [estate.PoolMemberSpec(address=Endpoint.parse("192.0.2.20:8443"))]
# Take the address and the members from a saved configuration, if the user gives one.
if args.scf:
    # Read the address and the pool from a snapshot.
    device = Adaptor.open({"east": ArchiveDriver(Connection.file(args.scf))}).device("east")
    # Read the virtual server and its default pool. The steps after this one use the view.
    view = device.load(ltm.Virtual, follow=["default_pool"])
    virtual = view.all(ltm.Virtual)[listener.name]
    pool = virtual.default_pool
    if pool is None:
        parser.error("the source virtual server needs a default pool")
    # Use the names and the addresses of the snapshot in the topology.
    backend = ObjectId.from_path("east", "ltm/pool", pool.name)
    destination = Endpoint.parse(str(virtual.destination))
    members = [
        estate.PoolMemberSpec(name=name.rpartition("/")[2], address=Endpoint.parse(name))
        for name in pool.members
    ]

manifest = build_checkout(backend, listener, destination, members)
if args.manifest_types:
    inspect_manifest_types(manifest)
    raise SystemExit(0)


if args.preview_drivers:
    read_archive_preview(manifest, args.scf)
    raise SystemExit(0)


# The simulated target has none of the objects at the start.
# The target starts without the objects, and it has a revision for each of them.
target = estate.FixtureBackend(
    observed=[
        estate.ObservedObject(obj.id, Observation(ObservationState.VERSIONED_ABSENT, "fixture-baseline"))
        for obj in manifest.objects
    ]
)

if args.explain:
    explain_fixture(manifest, target)
    raise SystemExit(0)


# Check the deployment, and continue only if there is no blocker.
deployment = estate.Estate(manifest, target)
# Make sure that nothing prevents the deployment, and then deploy.
check = deployment.check()
if not check.ready:
    raise SystemExit(check.blockers)
result = deployment.deploy()
print(result.mode)
