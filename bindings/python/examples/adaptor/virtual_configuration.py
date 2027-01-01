# SPDX-License-Identifier: MIT

"""Show a virtual server's destination, default pool and iRules.

Read a device over HTTPS or supply an SCF with --archive. For a device, set
BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD. Use --follow to load the
linked pool, its nodes and the iRules into the view.
"""

import argparse
from os import environ

from bigip_control import Adaptor, ArchiveDriver, Connection, Device, Providers, TmshDriver
from bigip_control.model import ltm


def device_options(args):
    # Use a saved configuration, or connect to the device from the environment variables.
    if args.archive:
        return ArchiveDriver(Connection.file(args.archive), format="scf"), Providers.in_memory()
    host = environ["BIGIP_HOST"]
    port = int(environ.get("BIGIP_REST_PORT", "443"))
    authority = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
    connection = Connection.https(
        authority, environ["BIGIP_USERNAME"],
        verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
        ca_file=environ.get("BIGIP_CA_FILE"),
    )
    providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])
    driver = TmshDriver(Connection.shell_over_rest(connection)) if args.tmsh else connection
    return driver, providers


def read_listener(device: Device, path: str) -> ltm.Virtual:
    key = device.key(ltm.Virtual, path)
    # Load only the virtual server.
    view = device.load(keys=[key])
    virtual = view.get(key)
    if virtual is None:
        raise SystemExit(f"{path} is not present")

    rules = virtual.rules.names
    listener = virtual.destination
    if listener is None:
        raise SystemExit(f"{path} has no destination")
    # The destination has an address, a route domain and a port. An archive gives no revision.
    domain = listener.route_domain if listener.route_domain is not None else "-"
    revision = virtual.observation.revision if virtual.observation else None
    links: ltm.VirtualLinks = virtual.links
    print(listener.ip, domain, listener.port, revision or "-")
    print("pool", links.default_pool.name or "-")
    for rule in rules:
        print("rule", rule)
    return virtual


def read_pool_and_rules(device: Device, path: str) -> None:
    key = device.key(ltm.Virtual, path)
    # Follow the links to the pool, its members, their nodes and the iRules. One load reads them
    # all.
    view = device.load(keys=[key], follow=["default_pool.members.node", "rules"])
    virtual = view.get(key)
    if virtual is None:
        raise SystemExit(f"{path} is not present")
    pool = virtual.default_pool
    if pool is None:
        raise SystemExit(f"{path} has no pool")
    print(f"Followed: {pool.name}")
    for member in pool.members.values():
        reference = member.links.node
        if reference.reason:
            print(f"Node link: {reference.name} ({reference.reason})")
        elif reference.name:
            node: ltm.Node = member.node
            address = node.address
            print(f"Node: {node.name} {address.ip if address else '-'}")
    for rule in virtual.rules:
        if isinstance(rule, ltm.Rule):
            definition_state = "available" if rule.definition else "empty"
            print(f"Rule: {rule.name}, definition {definition_state}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("virtual", help="qualified virtual server path")
    carrier = parser.add_mutually_exclusive_group()
    carrier.add_argument("--tmsh", action="store_true", help="read through tmsh over the HTTPS connection")
    carrier.add_argument("--archive", help="read from a local SCF file")
    parser.add_argument("--follow", action="store_true", help="read the linked objects too")
    args = parser.parse_args()
    driver, providers = device_options(args)
    with Adaptor.open({"site": driver}, providers) as adaptor:
        device = adaptor.device("site")
        virtual = read_listener(device, args.virtual)
        if args.follow:
            print(f"Pool link before follow: {virtual.links.default_pool.reason or 'resolved'}")
            read_pool_and_rules(device, args.virtual)


if __name__ == "__main__":
    main()
