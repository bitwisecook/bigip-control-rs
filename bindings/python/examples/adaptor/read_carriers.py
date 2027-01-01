# SPDX-License-Identifier: MIT

"""Read one pool through REST, tmsh and an SCF archive."""

from bigip_control import Adaptor, ArchiveDriver, Connection, RestDriver, TmshDriver, pool
from bigip_control.transport.fixture import FixtureDevice

POOL = "/Common/checkout"
MEMBER = "/Common/web1:8443"
SCF = b"""
ltm pool /Common/checkout {
    members {
        /Common/web1:8443 {
            address 192.0.2.10
            ratio 2
        }
    }
}
"""


# The same code reads the pool from each source.
def read_ratio(authority, driver):
    with Adaptor.open({authority: driver}) as adaptor:
        device = adaptor.device(authority)
        key = pool(POOL)
        view = device.load(keys=[key])
        member, = view.get(key).members.values()
        return member.ratio


def read_management():
    # Connect two drivers to one device. One of them uses iControl REST, and the other one uses
    # tmsh.
    fixture = FixtureDevice.with_pool(POOL, [(MEMBER, 2)])
    rest = RestDriver(Connection.exchange(fixture))
    tmsh = TmshDriver(Connection.fixture(fixture))
    assert rest.connection.kind == "exchange"
    assert read_ratio("rest", rest) == 2
    rest_reads = fixture.log
    assert rest_reads and all(method == "GET" for method, _ in rest_reads)
    assert read_ratio("tmsh", tmsh) == 2
    tmsh_reads = fixture.log[len(rest_reads):]
    assert tmsh_reads and all(action == "TMSH" and " ; list " in command for action, command in tmsh_reads)
    print("REST and tmsh: ratio 2")
    assert fixture.commits == 0


def read_archive():
    # A saved configuration file is a source too. It gives the same class of object.
    archive = ArchiveDriver(Connection.bytes("checkout.scf", SCF), format="scf")
    assert read_ratio("archive", archive) == 2
    print("SCF: ratio 2")


if __name__ == "__main__":
    read_management()
    read_archive()
