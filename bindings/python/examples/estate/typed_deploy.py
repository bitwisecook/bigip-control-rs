# SPDX-License-Identifier: MIT

"""Deploy a typed checkout topology in an isolated estate.

The topology has a pool and a virtual server on an LTM device, and a DNS name on a DNS
device. The program uses a simulated target, so it changes no BIG-IP system.

    python typed_deploy.py --scf checkout.scf
"""

import argparse

from bigip_control import Adaptor, ArchiveDriver, Connection, Endpoint, estate
from bigip_control.estate import Observation, ObservationState
from bigip_control.model import ObjectId, ltm

parser = argparse.ArgumentParser(description="Deploy a typed checkout topology")
parser.add_argument("--scf", help="Use an SCF snapshot to supply the desired LTM destination and pool")
args = parser.parse_args()

# Give each object an identity: the device, the kind and the full path.
backend = ObjectId.from_path("east", "ltm/pool", "/Common/checkout-backend")
listener = ObjectId.from_path("east", "ltm/virtual", "/Common/checkout")
member = ObjectId.from_path("dns", "gtm/server/virtual-servers", "/Common/checkout-east")
dns_pool = ObjectId.from_path("dns", "gtm/pool/a", "/Common/checkout-a")
wide_ip = ObjectId.from_path("dns", "gtm/wideip/a", "/Common/checkout.example.net")
# Without --scf, use this address for clients, and this pool member.
destination = Endpoint.parse("192.0.2.10:443")
members = [Endpoint.parse("192.0.2.20:8443")]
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

# The manifest has the devices, the path of the traffic and the objects.
# The last value of each object names the objects that must exist before it.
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

# The simulated target has none of the objects at the start.
target = estate.FixtureBackend(
    observed=[
        estate.ObservedObject(obj.id, Observation(ObservationState.VERSIONED_ABSENT, "fixture-baseline"))
        for obj in manifest.objects
    ]
)

deployment = estate.Estate(manifest, target)
# Make sure that nothing prevents the deployment, and then deploy.
check = deployment.check()
if not check.ready:
    raise SystemExit(check.blockers)
result = deployment.deploy()
print(result.mode)
