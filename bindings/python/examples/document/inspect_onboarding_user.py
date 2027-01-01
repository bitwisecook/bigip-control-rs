# SPDX-License-Identifier: MIT

"""Inspect a declared user's role and projected shell in local onboarding input."""

from bigip_control.document import Document, onboarding
from bigip_control.model import auth


def read_declaration() -> Document:
    data = {
        "class": "Device",
        "schemaVersion": "1.47.0",
        "Common": {
            "class": "Tenant",
            "observer": {
                "class": "User",
                "userType": "regular",
                "shell": "none",
                "partitionAccess": {"Common": {"role": "guest"}},
            },
        },
    }
    # Read the declaration and check it against the schema. This connects to no device.
    declaration = onboarding.parse(data)
    assert not declaration.findings
    return declaration


def find_user(declaration: Document) -> onboarding.UserRegular:
    device = declaration.root
    assert isinstance(device, onboarding.Device)
    common = device.common
    assert isinstance(common, onboarding.Tenant)
    # Select the users by their class. Then find one of them by name.
    user = common.objects.of(onboarding.User)["observer"]
    assert isinstance(user, onboarding.UserRegular)
    assert user.user_type == onboarding.UserUserType.REGULAR
    return user


def read_access(user: onboarding.UserRegular) -> None:
    access = user.partition_access
    assert isinstance(access, onboarding.UserRegularPartitionAccess)
    common = access.common
    assert isinstance(common, onboarding.PartitionAccess)
    # The role is for the partition "Common". The user has no role for all partitions.
    assert common.role == onboarding.PartitionAccessRole.GUEST
    assert access.all_partitions is None
    print(f"Declared Common role: {common.role}")


def inspect_projection(user: onboarding.UserRegular) -> None:
    # The native object has the shell of the user.
    projected = user.object
    assert isinstance(projected, auth.User)
    assert projected.name == "observer" and projected.shell == auth.UserShell.NONE
    print(f"Projected {projected.name} shell: {projected.shell}")


if __name__ == "__main__":
    user = find_user(read_declaration())
    read_access(user)
    inspect_projection(user)
