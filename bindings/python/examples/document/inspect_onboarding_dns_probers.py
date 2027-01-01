# SPDX-License-Identifier: MIT

"""Read DNS prober members and general synchronisation settings locally."""

from bigip_control.document import DeviceLink, Document, onboarding
from bigip_control.model import gtm

DECLARATION = {
    "class": "Device", "schemaVersion": "1.47.0",
    "Common": {
        "class": "Tenant",
        "reviewDc": {"class": "GSLBDataCenter", "enabled": True, "location": "Example site"},
        "reviewServer": {"class": "GSLBServer", "serverType": "generic-host", "dataCenter": "reviewDc",
            "devices": [{"address": "198.51.100.40"}]},
        "reviewProbers": {"class": "GSLBProberPool", "lbMode": "round-robin", "enabled": True,
            "members": [{"server": "reviewServer", "enabled": True, "remark": "Local member"},
                        {"server": "/Common/externalServer", "enabled": False, "remark": "External member"}]},
        "reviewGlobals": {"class": "GSLBGlobals", "general": {
            "synchronizationEnabled": False, "synchronizationGroupName": "reviewGroup",
            "synchronizationTimeTolerance": 12, "synchronizationTimeout": 90, "synchronizeZoneFiles": False,
        }},
    },
}


def inspect_members(pool: onboarding.GslbProberPool) -> None:
    assert pool.members is not None
    # One server is in the declaration. The other one is already on the device, so it stays a
    # reference.
    local, external = pool.members
    assert isinstance(local, onboarding.GslbProberPoolMembers)
    assert isinstance(external, onboarding.GslbProberPoolMembers)
    assert isinstance(local.server, onboarding.GslbServer)
    assert local.enabled is True and local.remark == "Local member"
    external_link = external.server
    assert isinstance(external_link, DeviceLink)
    assert external_link.path == "/Common/externalServer" and external_link.kinds == ("gtm/server",)
    assert external.enabled is False
    print(f"Declared members: local server enabled {local.enabled}; external {external_link.path} enabled {external.enabled}")


def inspect_pool(document: Document) -> None:
    pool = document.at("/Common/reviewProbers")
    assert isinstance(pool, onboarding.GslbProberPool)
    assert pool.lb_mode == onboarding.GslbProberPoolLbMode.ROUND_ROBIN and pool.enabled is True
    inspect_members(pool)
    projected = pool.object
    assert isinstance(projected, gtm.ProberPool) and projected.enabled is True
    assert str(projected.load_balancing_mode) == str(pool.lb_mode)
    # The native object keeps the two names as they are in the declaration.
    native_local = projected.members["reviewServer"]
    native_external = projected.members["/Common/externalServer"]
    assert isinstance(native_local, gtm.ProberPoolMember) and native_local.enabled is True
    assert isinstance(native_external, gtm.ProberPoolMember) and native_external.enabled is False
    print(f"Projected pool {projected.name}: {projected.load_balancing_mode}, reviewServer {native_local.enabled}, /Common/externalServer {native_external.enabled}")


def inspect_general(globals_: onboarding.GslbGlobals) -> None:
    general = globals_.general
    assert isinstance(general, onboarding.GslbGlobalsGeneral)
    # These settings tell how the DNS devices of one group synchronise.
    assert general.synchronization_enabled is False and general.synchronize_zone_files is False
    assert general.synchronization_group_name == "reviewGroup"
    assert (general.synchronization_time_tolerance, general.synchronization_timeout) == (12, 90)
    print(f"Declared DNS synchronisation: {general.synchronization_group_name}, enabled {general.synchronization_enabled}, zones {general.synchronize_zone_files}")


def inspect_globals(document: Document) -> None:
    globals_ = document.at("/Common/reviewGlobals")
    assert isinstance(globals_, onboarding.GslbGlobals)
    inspect_general(globals_)
    # This part makes one native object, and that object has no name.
    (native,) = globals_.native_objects
    assert isinstance(native, gtm.GlobalSettingsGeneral) and native.name == ""
    assert native.synchronization is False and native.synchronize_zone_files is False
    assert native.synchronization_group_name == "reviewGroup"
    assert (native.synchronization_time_tolerance, native.synchronization_timeout) == (12, 90)
    print(f"Projected DNS settings: group {native.synchronization_group_name}, tolerance {native.synchronization_time_tolerance} s, timeout {native.synchronization_timeout} s")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = onboarding.parse(DECLARATION)
    assert not document.findings
    inspect_pool(document)
    inspect_globals(document)
