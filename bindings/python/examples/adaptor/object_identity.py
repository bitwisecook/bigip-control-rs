# SPDX-License-Identifier: MIT

"""Resolve BIG-IP object paths and distinguish the same path on two devices."""

from bigip_control.model import Folder, ObjectId, ObjectPath, Partition


def main():
    # A partition has folders, and a folder has objects. The path of an object has all these
    # names.
    partition = Partition("TenantA")
    folder = Folder(f"{partition.root}/checkout")
    virtual = ObjectPath(f"{folder}/listener")
    # Find a relative name from the folder of the virtual server, as BIG-IP does.
    pool = virtual.resolve("backend")
    # Two devices can have an object with the same path. The identity has the name of the device
    # too, so these two are not equal.
    east = ObjectId.from_path("east", "ltm/pool", pool)
    west = ObjectId.from_path("west", "ltm/pool", pool)

    assert east.path == west.path == "/TenantA/checkout/backend"
    assert east != west
    assert pool.partition == partition
    assert folder.parent == partition.root
    print(f"{east.authority} {east.kind} {east.name}")


if __name__ == "__main__":
    main()
