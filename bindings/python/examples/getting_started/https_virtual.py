# SPDX-License-Identifier: MIT

"""Create, inspect, modify and remove a fixture HTTPS configuration."""

from bigip_control import Adaptor, Connection, RestDriver
from bigip_control.model import ltm
from bigip_control.transport.fixture import FixtureDevice

POOL = "/Common/start-pool"
PROFILE = "/Common/start-tls"
LISTENER = "/Common/start-https"


def apply(tx):
    tx.load()
    preview = tx.preview().as_dict()
    assert not preview["blockers"], preview["blockers"]
    assert preview["units"], "expected a configuration change"
    assert tx.commit().committed


def main():
    # Keep one unrelated object in the fixture to check cleanup scope.
    sentinel = "/Common/start-sentinel"
    fixture = FixtureDevice.with_pool(sentinel, [])
    with Adaptor.open({"lab": RestDriver(Connection.exchange(fixture))}) as adaptor:
        device = adaptor.device("lab")
        pool = device.key("ltm/pool", POOL)
        profile = device.key("ltm/profile/client-ssl", PROFILE)
        listener = device.key("ltm/virtual", LISTENER)
        create = device.transaction("create-https")
        create.add(pool, {"description": "checkout"})
        create.add(profile, {"defaults-from": "/Common/clientssl"})
        create.add(listener, {
            "destination": "/Common/192.0.2.10:443",
            "ip-protocol": "tcp",
            "default-pool": POOL,
            "profiles": [PROFILE],
        })
        apply(create)
        view = device.load(ltm.Virtual, LISTENER)
        virtual = view.get(ltm.Virtual, LISTENER)
        assert virtual is not None and virtual.destination.port == 443
        assert set(virtual.links.profiles) == {PROFILE, "/Common/tcp"}
        assert virtual.links.default_pool.name == POOL
        created_pool = device.load(ltm.Pool, POOL).get(ltm.Pool, POOL)
        assert created_pool is not None and created_pool.description == "checkout"
        print(f"Created {LISTENER} on port 443 with {PROFILE}")

        modify = device.transaction("modify-https")
        modify.set(pool, ["description"], "checkout ready")
        apply(modify)
        pool_after = device.load(ltm.Pool, POOL).get(ltm.Pool, POOL)
        assert pool_after is not None and pool_after.description == "checkout ready"
        print(f"Updated {POOL}: {pool_after.description}")

        # Delete consumers before their dependencies.
        remove_listener = device.transaction("remove-https")
        remove_listener.delete(listener)
        apply(remove_listener)
        remove_dependencies = device.transaction("remove-https-dependencies")
        remove_dependencies.delete(profile)
        remove_dependencies.delete(pool)
        apply(remove_dependencies)
        for kind, path in ((ltm.Virtual, LISTENER), (ltm.Pool, POOL), (ltm.ProfileClientSsl, PROFILE)):
            assert device.load(kind, path).get(kind, path) is None
        assert device.load(ltm.Pool, sentinel).get(ltm.Pool, sentinel) is not None
        print("Removed listener, pool and profile; unrelated pool remains")


if __name__ == "__main__":
    main()
