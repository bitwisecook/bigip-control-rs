# SPDX-License-Identifier: MIT

"""Create an HTTPS virtual server, change it and remove it.

The program uses a simulated device, so it needs no address and no password.
It changes only the objects that it creates.
"""

from bigip_control import Adaptor, Connection, Device, RestDriver
from bigip_control.model import ltm
from bigip_control.transport.fixture import FixtureDevice

POOL = "/Common/shop"
SERVER = "/Common/192.0.2.21:8080"
TLS = "/Common/shop-tls"
LISTENER = "/Common/shop-https"


def create(device: Device) -> None:
    # Put all the objects in one transaction. The device creates all of them, or none.
    tx = device.transaction("shop-create")

    # The pool sends the traffic to one web server.
    pool = device.key(ltm.Pool, POOL)
    tx.add(pool, {"load-balancing-mode": "round-robin"})
    tx.add(pool.part("ltm/pool/members", SERVER), {"address": "192.0.2.21", "ratio": 1})

    # The client SSL profile has the site name that a browser asks for.
    # It uses the certificate and key of its parent profile, which each device has.
    tx.add(device.key(ltm.ProfileClientSsl, TLS), {"server-name": "shop.example.test"})

    # The virtual server receives the HTTPS traffic and sends it to the pool.
    listener = device.key(ltm.Virtual, LISTENER)
    tx.add(
        listener,
        {"destination": "/Common/192.0.2.10:443", "ip-protocol": "tcp", "default-pool": POOL},
    )
    # The profile is for the connections from the clients.
    tx.add(listener.part("ltm/virtual/profiles", TLS), {"context": "clientside"})

    # Read the device, then make sure that nothing blocks the change. The preview writes nothing.
    tx.load()
    preview = tx.preview()
    assert preview.is_ready(), [str(blocker) for blocker in preview.blockers]
    # Write the change. The limit is for the wait, and not for the work of the device.
    assert tx.commit(timeout=30).committed


def show(device: Device) -> None:
    # Read the virtual server again, and follow its link to the pool.
    view = device.load(ltm.Virtual, LISTENER, follow=["default-pool"])
    listener = view[device.key(ltm.Virtual, LISTENER)]
    [member] = listener.default_pool.members.values()
    # Read the client SSL profile.
    tls = device.load(ltm.ProfileClientSsl, TLS)[device.key(ltm.ProfileClientSsl, TLS)]
    # The line has the address, the site name, and the web server with its ratio.
    print(f"{listener.destination} {tls.server_name} -> {member.name} ratio {member.ratio}")


def change(device: Device) -> None:
    # Change the site name of the profile and the ratio of the member, in one transaction.
    tx = device.transaction("shop-change")
    tx.edit(device.key(ltm.ProfileClientSsl, TLS)).server_name = "store.example.test"
    tx.edit(device.key(ltm.Pool, POOL)).members[SERVER].ratio = 3
    assert tx.commit(timeout=30).committed


def remove(device: Device) -> None:
    # Delete the virtual server first, because it uses the profile and the pool.
    tx = device.transaction("shop-remove")
    tx.delete(device.key(ltm.Virtual, LISTENER))
    tx.delete(device.key(ltm.ProfileClientSsl, TLS))
    tx.delete(device.key(ltm.Pool, POOL))
    assert tx.commit(timeout=30).committed


def main() -> None:
    # The simulated device has one pool, which belongs to another application.
    simulator = FixtureDevice.with_pool("/Common/other", [("/Common/web9:80", 1)])
    with Adaptor.open({"edge": RestDriver(Connection.exchange(simulator))}) as adaptor:
        device = adaptor.device("edge")
        create(device)
        show(device)
        change(device)
        show(device)
        remove(device)
        # Read the names again. Only the pool of the other application stays.
        names = [key.name for kind in (ltm.Virtual, ltm.Pool) for key in device.names(kind)]
        print("After the removal:", *names)


if __name__ == "__main__":
    main()
