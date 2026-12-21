# SPDX-License-Identifier: MIT

"""Deploy a typed checkout topology in an isolated estate."""

import argparse

from bigip_control import ArchiveDriver, Connection
from bigip_control import Endpoint, transport, estate
from bigip_control.adaptor import Adaptor, ObjectId, Observation, ObservationState

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--scf", help="Use an SCF snapshot to supply the desired LTM destination and pool")
args = parser.parse_args()

backend = ObjectId.from_path("east", "ltm/pool", "/Common/checkout-backend")
listener = ObjectId.from_path("east", "ltm/virtual", "/Common/checkout")
member = ObjectId.from_path("dns", "gtm/server/virtual-servers", "/Common/checkout-east")
dns_pool = ObjectId.from_path("dns", "gtm/pool/a", "/Common/checkout-a")
wide_ip = ObjectId.from_path("dns", "gtm/wideip/a", "/Common/checkout.example.net")
destination = Endpoint.parse("192.0.2.10:443")
members = [Endpoint.parse("192.0.2.20:8443")]
if args.scf:
    appliance = Adaptor(driver=ArchiveDriver(Connection.file(args.scf)), authority="east")
    virtual = appliance.virtual_server(listener.name)
    pool = virtual.pool
    if pool is None:
        parser.error("the source virtual server needs a default pool")
    listener, backend = virtual.id, pool.id
    destination = virtual.destination
    members = [
        estate.PoolMemberSpec(name=member.name, address=member.endpoint)
        for member in pool.members if member.endpoint is not None
    ]

manifest = estate.Manifest(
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

target = estate.FixtureBackend(
    observed=[
        estate.ObservedObject(obj.id, Observation(ObservationState.VERSIONED_ABSENT, "fixture-baseline"))
        for obj in manifest.objects
    ]
)

deployment = estate.Estate(manifest, target)
check = deployment.check()
if not check.ready:
    raise SystemExit(check.blockers)
result = deployment.deploy()
print(result.mode)
