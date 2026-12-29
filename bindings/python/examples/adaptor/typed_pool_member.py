# SPDX-License-Identifier: MIT

"""Read and update a typed pool member on a simulated BIG-IP."""

from bigip_control import Adaptor, Connection, RestDriver
from bigip_control.model.ltm import Pool, PoolEdit, PoolMember, PoolMemberEdit
from bigip_control.transport.fixture import FixtureDevice

POOL = "/P/checkout"
MEMBER_PATH = "/P/web1:8443"
MEMBER_NAME = "web1:8443"


def read_member(device) -> PoolMember:
    view = device.load(keys=[device.key(Pool, POOL)])
    observed = view.get(Pool, POOL)
    assert observed is not None
    return observed.members[MEMBER_PATH]


def main():
    fixture = FixtureDevice.with_pool(POOL, [(MEMBER_PATH, 2)])
    driver = RestDriver(Connection.exchange(fixture))
    with Adaptor.open({"east": driver}) as adaptor:
        device = adaptor.device("east")
        before = read_member(device)
        assert before.ratio == 2

        with device.transaction("checkout-ratio") as tx:
            draft: PoolEdit = tx.edit(device.key(Pool, POOL))
            member: PoolMemberEdit = draft.members[MEMBER_NAME]
            member.ratio = 6
            assert fixture.ratio(POOL, MEMBER_PATH) == 2
            assert tx.commit().committed

        after = read_member(device)
        assert after.ratio == 6 and before.ratio == 2
        assert fixture.commits == 1
        print(f"Ratio: {before.ratio} -> {after.ratio}")


if __name__ == "__main__":
    main()
