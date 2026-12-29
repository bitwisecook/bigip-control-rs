# SPDX-License-Identifier: MIT

"""Inspect three link results in a saved LTM pool and node configuration."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.errors import NotLoadedError
from bigip_control.model import ltm

POOL = "/Common/review-backends"
MEMBER = "/Common/review-node:8443"
NODE = "/Common/review-node"
CONFIGURATION = """
ltm pool /Common/review-backends {
    gateway-failsafe-device /Common/edge-peer
    members {
        /Common/review-node:8443 {
            address 192.0.2.90
        }
    }
}
ltm node /Common/review-node {
    address 192.0.2.90
    app-service none
}
"""


def inspect_pool_link(device: Device) -> ltm.Pool:
    view = device.load(ltm.Pool, POOL, follow=[])
    pool = view.get(ltm.Pool, POOL)
    assert isinstance(pool, ltm.Pool)
    links = pool.links
    assert isinstance(links, ltm.PoolLinks)
    link = links.gateway_failsafe_device
    assert link.name == "/Common/edge-peer" and link.reason == "not-loaded"
    print(f"Pool failsafe device: {link.name} ({link.reason})")
    return pool


def inspect_member_link(device: Device, pool: ltm.Pool) -> ltm.Node:
    member = pool.members[MEMBER]
    links = member.links
    assert isinstance(links, ltm.PoolMemberLinks)
    link = links.node
    assert link.name == NODE and link.reason == "not-loaded"
    print(f"Member node: {link.name} ({link.reason})")
    view = device.load(ltm.Pool, POOL, follow=["members.node"])
    loaded_pool = view.get(ltm.Pool, POOL)
    assert loaded_pool is not None
    loaded_member = loaded_pool.members[MEMBER]
    assert loaded_member.links.node.reason is None
    node = loaded_member.node
    assert isinstance(node, ltm.Node) and node.name == NODE
    assert str(node.address) == "192.0.2.90"
    print(f"Loaded node: {node.name}, address {node.address}")
    return node


def inspect_node_links(node: ltm.Node) -> None:
    links = node.links
    assert isinstance(links, ltm.NodeLinks)
    state = node.field_state("app-service")
    assert state.state == "opaque"
    try:
        _ = links.app_service
    except NotLoadedError as error:
        assert error.code == "bigip.view.not-loaded"
        print(f"Node application service: {state.state} ({error.code})")
    else:
        raise AssertionError("Expected the saved source to leave this link opaque")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "pool-links.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            pool = inspect_pool_link(device)
            node = inspect_member_link(device, pool)
            inspect_node_links(node)
