# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Follow linked objects, then plan some renames.

The program shows the plan and changes nothing. With a path, it reads a configuration
as text. Without a path, it reads the device in BIGIP_HOST.

    python objects.py checkout.conf
"""

import argparse
from os import environ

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


def main():
    parser = argparse.ArgumentParser(description="Follow linked objects and plan renames")
    parser.add_argument("path", nargs="?", help="a whole configuration as text; otherwise read BIGIP_HOST")
    path = parser.parse_args().path
    device = open_device(path)
    view = objects.View.from_observations(device.load("ltm/virtual", follow=FOLLOW, whole=True))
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
