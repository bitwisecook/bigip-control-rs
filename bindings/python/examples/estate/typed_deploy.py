# SPDX-License-Identifier: MIT

"""Deploy a typed checkout topology in an isolated estate."""

import argparse

from bigip_control import Adaptor, ArchiveDriver, Connection, Endpoint, estate
from bigip_control.estate import Observation, ObservationState
from bigip_control.model import ObjectId, ltm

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
    device = Adaptor.open({"east": ArchiveDriver(Connection.file(args.scf))}).device("east")
    # Read the virtual server and its default pool. The steps after this one use the view.
    view = device.load(ltm.Virtual, follow=["default_pool"])
    virtual = view.all(ltm.Virtual)[listener.name]
    pool = virtual.default_pool
    if pool is None:
        parser.error("the source virtual server needs a default pool")
    backend = ObjectId.from_path("east", "ltm/pool", pool.name)
    destination = Endpoint.parse(str(virtual.destination))
    members = [
        estate.PoolMemberSpec(name=name.rpartition("/")[2], address=Endpoint.parse(name))
        for name in pool.members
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
