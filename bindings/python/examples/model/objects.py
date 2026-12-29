# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Follow linked objects, then plan some renames.

The program shows the plan and changes nothing. With a path, it reads a configuration
as text. Without a path, it reads the device in BIGIP_HOST.

    python objects.py checkout.conf

To inspect the read-only graph of a saved configuration, run:

    python objects.py --inspect checkout.conf

To preview a local rename and check two refusal paths, run:

    python objects.py --preview-plan checkout.conf

To check value conversion with an in-memory example and a synthetic archive, run:

    python objects.py --field-types
"""

import argparse
from os import environ
from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Providers, RestDriver
from bigip_control.model import ltm
from bigip_control.model import objects

# Read the virtual servers and these objects in one load.
FOLLOW = ("default-pool.members.node", "default-pool.monitor", "rules")


def open_device(path):
    if path:
        # A file needs no address and no password.
        driver = ArchiveDriver(Connection.file(path))
        return Adaptor.open({"site": driver}).device("site")
    host = environ["BIGIP_HOST"]
    port = int(environ.get("BIGIP_REST_PORT", "443"))
    authority = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
    # Always verify the certificate of a real device. Only the local test server has none.
    connection = Connection.https(
        authority, environ["BIGIP_USERNAME"],
        verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
        ca_file=environ.get("BIGIP_CA_FILE"),
    )
    providers = Providers(credentials=lambda authority, account: environ["BIGIP_PASSWORD"])
    return Adaptor.open({"site": RestDriver(connection)}, providers).device("site")


def named(link):
    """The name in a link, with the reason if the link does not resolve."""
    return link.path if link.reason is None else f"{link.path or 'none'} ({link.reason.value})"


def show(view):
    # Show each virtual server with its pool and its iRules.
    for vs in view.ltm.virtuals.values():
        print("virtual", vs.name, vs.destination, "on" if vs.enabled else "off")
        print("  pool", named(vs.links.default_pool))
        for rule in vs.rules:
            print("  rule", rule.name)
    # Show each pool with its members, its monitors and the objects that use it.
    for pool in view.ltm.pools.values():
        print("pool", pool.name, pool.load_balancing_mode)
        if pool.description is not None:
            print("  description", pool.description)
        for member in pool.members.values():
            print("  member", member.name, member.destination, member.ratio, member.priority_group)
            print("    node", named(member.links.node))
        for monitor in pool.links.monitors:
            print("  monitor", named(monitor))
        for use in pool.used_by:
            # A name can be in a field, in a text or in the code of an iRule.
            how = "in text" if use.in_text else use.field.replace("_", "-")
            print("  used by", use.object, f"in code, by {use.field}" if use.in_code else how)
        if not pool.used_by.complete:
            print("  used by things that were not read, perhaps")


def refusals(view, pool):
    # A draft is a copy that the program can change. Try to delete the pool in it.
    # The draft refuses this if another object uses the pool.
    draft = view.draft()
    draft.delete(pool)
    for refusal in draft.check():
        users = "".join(f", {user.object}" for user in refusal.users)
        print(f"refused {refusal.reason} {refusal.object}{users}")


def change(view, remove):
    # Two pools change places: green gets the traffic, and blue becomes the spare.
    vs, spare = (view.ltm.virtuals[name] for name in ("/Shop/checkout", "/Shop/checkout_v6"))
    blue, green = vs.default_pool, view.ltm.pools["/Shop/green"]
    draft = view.draft()
    # Give the new names. The draft changes each link to these objects.
    draft.rename(blue, "/Shop/blue-old")
    draft.rename(green, "/Shop/green-live")
    draft.rename(view.ltm.nodes["/Common/web1"], "/Common/web1-a")
    # Change the pool of the two virtual servers.
    live = draft.edit(vs)
    live.default_pool = green
    live.description = "Moved to green"
    other = draft.edit(spare)
    other.default_pool = blue
    other.enabled = True
    # Change a member of the old pool, and clear the description. None clears a field.
    old = draft.edit(blue)
    old.members["/Common/web2:8443"].ratio = 5
    old.description = None
    # Add a new pool with one member.
    canary = draft.add(ltm.Pool, "/Shop/canary")
    canary.members.add(view.ltm.nodes["/Shop/v6"], 8443, ratio=1)
    # A copy ends with a deletion of the original. That is not safe on a device, thus BIG-IP must move the pools.
    move = ["ltm node"] if remove else ["ltm node", "ltm pool"]
    # The plan stops here. An iRule has a name in its code, and a person must examine it.
    try:
        draft.preview(move=move)
    except objects.PlanBlockedError as error:
        print("blocked", error.reason, *error.objects)
    # A person changed the iRule. Its code does not contain the old name of the pool.
    draft.reviewed(view[objects.ObjectRef("ltm rule", "/Shop/route")])
    if remove:
        draft.delete(view.ltm.pools["/Shop/images"])
        # The policy has the path /Shop/images in a condition, which is also the name of the pool.
        # A person examined the policy: it does not use the pool.
        draft.reviewed(view[objects.ObjectRef("ltm policy", "/Shop/paths")])
    return draft.preview(move=move)


def settings(fields):
    for name, setting in fields.items():
        value = setting.value
        if setting.links:
            value = ", ".join(str(link) for link in setting.links)
        elif isinstance(value, bool):
            value = str(value).lower()
        print("  set" if value is not None else "  clear", name.replace("_", "-"), *[value] * (value is not None))


def report(plan):
    # Show the text that a person must examine, and then the steps in a safe order.
    for item in plan.review:
        print(f"review {item.user}: {item.old} becomes {item.new}")
    for step in plan.steps:
        if isinstance(step, objects.Create):
            print("create", step.object, *(["from", step.copy_of] if step.copy_of else []))
            settings(step.settings)
        elif isinstance(step, objects.Move):
            print("move", step.object, "to", step.to)
        elif isinstance(step, objects.Change):
            print("change", step.object)
            settings(step.settings)
        else:
            print("delete", step.object)


def inspect_listener(device):
    view: objects.View = objects.View.from_observations(device.load("ltm/virtual", follow=FOLLOW, whole=True))
    ltm_objects: objects.Ltm = view.ltm
    listeners: objects.Objects[objects.Virtual] = ltm_objects.virtuals
    listener: objects.Virtual = listeners["/Shop/checkout"]
    reference: objects.ObjectRef = listener.ref
    assert view.get(reference) == listener and view[reference] == listener
    pool: objects.Pool = listener.default_pool
    rule: objects.Rule = listener.rules[0]
    print(f"Listener: {listener.name}; pool {pool.name}; rule {rule.name}")

    members: objects.PoolMembers = pool.members
    parts: objects.Parts[objects.PoolMember] = members
    member: objects.PoolMember = parts["/Common/web1:8443"]
    node: objects.Node = member.node
    assert member.parent == pool
    print(f"Member: {member.name}; node {node.name}; ratio {member.ratio}")
    return view, listener, pool, member, rule


def inspect_links(view, listener, pool, member, rule):
    assert isinstance(objects.Virtual.default_pool, objects.Link)
    assert isinstance(objects.Virtual.rules, objects.LinkList)
    listener_links: objects.VirtualLinks = listener.links
    pool_link: objects.LinkState[objects.Pool] = listener_links.default_pool
    assert pool_link.get() == pool and pool_link.path == pool.name
    assert listener_links.rules[0].get() == rule
    member_links: objects.PoolMemberLinks = member.links
    assert member_links.node.get() == member.node

    pool_links: objects.PoolLinks = pool.links
    links: objects.Links = pool_links
    assert links is pool_links
    monitored, unread = pool_links.monitors
    monitor: objects.BigipObject = monitored.get()
    assert monitor.name == "/Common/checkout_http" and unread.reason is objects.Reason.NOT_LOADED
    try:
        unread.get()
    except objects.LinkError as error:
        assert error.reason is objects.Reason.NOT_LOADED
        print(f"Monitor: {monitor.name}; {error.target} {error.reason.value}")
    else:
        raise AssertionError("Expected the unread link to raise LinkError")

    other = view.ltm.virtuals["/Shop/checkout_v6"].links.default_pool
    idle = view.ltm.virtuals["/Shop/idle"].links.default_pool
    assert other.reason is objects.Reason.NOT_FOUND
    assert idle.reason is objects.Reason.NOT_CONFIGURED and idle.optional() is None
    try:
        view.ltm.pools["/Shop/missing"]
    except objects.ObjectNotFoundError as error:
        assert error.reason is objects.Reason.NOT_FOUND and error.code == "bigip.link.not-found"
        print(f"Other links: {other.reason.value}, {idle.reason.value}; lookup {error.code}")
    else:
        raise AssertionError("Expected ObjectNotFoundError from the missing pool lookup")


def inspect_uses(view, rule):
    uses: objects.Uses = view.ltm.pools["/Shop/green"].used_by
    use: objects.Use = uses[0]
    assert use.object == rule and use.in_code
    print(f"Reverse use: {use.object.name} calls {use.field}")


def plan_rename(view):
    draft: objects.Draft = view.draft()
    pool = view.ltm.pools["/Shop/green"]
    draft.rename(pool, "/Shop/green-live")
    draft.rename(view.ltm.nodes["/Common/web1"], "/Common/web1-a")
    listener = view.ltm.virtuals["/Shop/checkout"]
    draft.edit(listener).description = "Fixture rename"
    try:
        draft.preview(move=("ltm node",))
    except objects.PlanBlockedError as error:
        assert error.reason == "still_named" and error.objects[0].name == "/Shop/route"
        print(f"Before review: {error.code} ({error.objects[0].name})")
    else:
        raise AssertionError("Expected the fixture iRule name to require review")

    draft.reviewed(view.ltm.rules["/Shop/route"])
    plan: objects.Plan = draft.preview(move=("ltm node",))
    steps: tuple[objects.Step, ...] = plan.steps
    move, copy, delete, change = steps
    assert isinstance(move, objects.Move) and move.to.name == "/Common/web1-a"
    assert isinstance(copy, objects.Create) and copy.copy_of == pool.ref
    assert isinstance(delete, objects.Delete) and delete.object == pool.ref
    assert isinstance(change, objects.Change)
    setting: objects.Setting = change.settings["description"]
    assert setting.value == "Fixture rename" and not setting.links
    assert listener.description != setting.value
    review: objects.Review = plan.review[0]
    assert review.user.name == "/Shop/route" and review.new.name == "/Shop/green-live"
    print(f"Plan: {', '.join(type(step).__name__ for step in steps)}; review {review.user.name}")


def check_removal(device, view):
    pool = view.ltm.pools["/Shop/blue"]
    removing: objects.Draft = view.draft()
    removing.delete(pool)
    refusal: objects.Refusal = removing.check()[0]
    user: objects.User = refusal.users[0]
    assert refusal.reason == "in_use" and user.object.name == "/Shop/checkout"
    print(f"Removal: {refusal.reason}; user {user.object.name}")
    foreign = objects.View.from_observations(device.load("ltm/virtual", follow=FOLLOW, whole=True))
    try:
        removing.delete(foreign.ltm.pools["/Shop/green"])
    except objects.EditError as error:
        assert error.code == "bigip.edit.refused" and removing.check()[0] == refusal
        print(f"Different view: {error.code}")
    else:
        raise AssertionError("Expected an object from a different view to be refused")


def read_graph_field(target: objects.ObjectT, column: objects.Value[objects.T]) -> objects.T:
    return column.read(target)


def inspect_field_values():
    host: objects.Record = {"ip": "192.0.2.10", "route_domain": 7}
    endpoint: objects.Record = {**host, "port": 443}
    address = objects.address(host)
    destination = objects.destination(endpoint)
    assert address is not None and destination is not None
    assert objects.address(endpoint) is None and objects.destination(host) is None
    assert address.route_domain == destination.route_domain == 7 and destination.port == 443
    print(f"Shape: {address}; {destination}")

    text = objects.text(17)
    number = objects.number(17)
    flag = objects.flag(True)
    assert text == "17" and number == 17 and flag is True
    assert objects.number(True) is None and objects.flag("true") is None
    print(f"Scalar: text={text}; number={number}; flag={flag}")

    with TemporaryDirectory() as directory:
        path = Path(directory) / "unrecognised.conf"
        path.write_text("ltm virtual /Common/checkout {\n    destination unexpected:https\n    enabled\n}\n")
        device = open_device(str(path))
        view = objects.View.from_observations(device.load("ltm/virtual", whole=True))
        virtual = view.ltm.virtuals["/Common/checkout"]
        try:
            read_graph_field(virtual, objects.Virtual.destination)
        except objects.NotRecognisedError as error:
            assert error.code == "bigip.view.not-recognised"
            enabled = read_graph_field(virtual, objects.Virtual.enabled)
            assert enabled is True
            print(f"Refusal: {error.code}; enabled={enabled}")
        else:
            raise AssertionError("Expected the typed field to refuse an unrecognised destination")


def main():
    parser = argparse.ArgumentParser(description="Follow linked objects and plan renames")
    parser.add_argument("path", nargs="?", help="a whole configuration as text; otherwise read BIGIP_HOST")
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--inspect", action="store_true", help="Inspect the saved object graph and link coverage")
    modes.add_argument("--preview-plan", action="store_true", help="Preview a rename and check refusals in a saved graph")
    modes.add_argument("--field-types", action="store_true", help="Check field types using synthetic values")
    args = parser.parse_args()
    if args.field_types:
        inspect_field_values()
        return
    path = args.path
    if (args.inspect or args.preview_plan) and path is None:
        parser.error("--inspect and --preview-plan each require a configuration file")
    device = open_device(path)
    if args.inspect:
        view, listener, pool, member, rule = inspect_listener(device)
        inspect_links(view, listener, pool, member, rule)
        inspect_uses(view, rule)
        return
    view = objects.View.from_observations(device.load("ltm/virtual", follow=FOLLOW, whole=True))
    if args.preview_plan:
        plan_rename(view)
        check_removal(device, view)
        return
    show(view)
    # Show why it is not possible to delete these two pools.
    refusals(view, view.ltm.pools["/Shop/blue"])
    refusals(view, view.ltm.pools["/Shop/images"])
    try:
        # A draft takes only objects of its own view. An object of a different read can be old.
        other = objects.View.from_observations(device.load("ltm/virtual", follow=FOLLOW, whole=True))
        view.draft().delete(other.ltm.pools["/Shop/blue"])
    except objects.EditError:
        print("refused an object from another view")
    # A read from a device cannot prove that a pool is unused. Thus delete only if the source is text.
    report(change(view, remove=path is not None))


if __name__ == "__main__":
    main()
