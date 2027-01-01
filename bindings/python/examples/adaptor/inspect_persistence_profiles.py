# SPDX-License-Identifier: MIT

"""Inspect saved cookie and source-address persistence profiles."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm

CONFIGURATION = """
ltm persistence cookie /Common/cart-cookie {
    defaults-from /Common/cookie
    method insert
    cookie-name example_session
    expiration 0
}
ltm persistence cookie /Common/cookie {
    method insert
}
ltm persistence source-addr /Common/cart-source {
    defaults-from /Common/source_addr
    mask 255.255.255.0
    timeout 120
}
ltm virtual /Common/checkout {
    destination /Common/192.0.2.7:443
    fallback-persistence /Common/cart-source
}
"""


def inspect_cookie(device: Device) -> None:
    name = "/Common/cart-cookie"
    # A persistence profile sends a client to the same server again. This one puts a cookie in the
    # response.
    view = device.load(ltm.PersistenceCookie, name, follow=["defaults_from"])
    cookie = view.get(ltm.PersistenceCookie, name)
    assert cookie is not None
    assert cookie.method == ltm.PersistenceCookieMethod.INSERT
    assert cookie.cookie_name == "example_session" and cookie.expiration == "0"
    links: ltm.PersistenceCookieLinks = cookie.links
    parent = links.defaults_from
    assert parent.reason is None and parent.get().name == "/Common/cookie"
    print(f"Cookie profile: {cookie.method} {cookie.cookie_name}; parent {parent.name} loaded")


def inspect_fallback(device: Device) -> None:
    name = "/Common/checkout"
    # A virtual server can have a second method, for a client that does not accept the first one.
    shallow = device.load(ltm.Virtual, name).get(ltm.Virtual, name)
    assert shallow is not None
    reference = shallow.links.fallback_persistence
    assert reference.name == "/Common/cart-source" and reference.reason == "not-loaded"

    view = device.load(ltm.Virtual, name, follow=["fallback_persistence"])
    followed = view.get(ltm.Virtual, name)
    assert followed is not None
    # Follow the link. This method uses the address of the client, and the mask is for one network
    # of clients.
    profile = followed.links.fallback_persistence.get()
    assert isinstance(profile, ltm.PersistenceSourceAddr)
    assert str(profile.mask) == "255.255.255.0" and profile.timeout == 120
    links: ltm.PersistenceSourceAddrLinks = profile.links
    parent = links.defaults_from
    assert parent.name == "/Common/source_addr" and parent.reason == "not-loaded"
    print(f"Saved fallback: {profile.name}, mask {profile.mask}, timeout {profile.timeout} s")
    print(f"Source-address parent: {parent.name} {parent.reason}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "persistence.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_cookie(device)
            inspect_fallback(device)
