# SPDX-License-Identifier: MIT

"""Inspect a listener's saved HTTP and HTTP/2 profile settings."""

import argparse
from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm

CONFIGURATION = """
ltm profile http /Common/edge-http {
    defaults-from /Common/http
    proxy-type reverse
    request-chunking preserve
}
ltm profile http /Common/http {
    proxy-type reverse
}
ltm profile http2 /Common/edge-h2 {
    defaults-from /Common/http2
    activation-modes { alpn }
    concurrent-streams-per-connection 24
}
ltm virtual /Common/edge-listener {
    destination /Common/192.0.2.7:443
    profiles {
        /Common/edge-http { }
        /Common/edge-h2 { context clientside }
    }
}
"""


def read_profiles(device: Device) -> tuple[ltm.ProfileHttp, ltm.ProfileHttp2]:
    # Load the virtual server with its profiles. Then select each profile by its class.
    view = device.load(ltm.Virtual, "/Common/edge-listener", follow=["profiles"])
    listener = view.get(ltm.Virtual, "/Common/edge-listener")
    assert listener is not None
    (http,) = listener.profiles.of(ltm.ProfileHttp)
    (http2,) = listener.profiles.of(ltm.ProfileHttp2)
    return http, http2


def inspect_http(http: ltm.ProfileHttp) -> None:
    assert http.proxy_type == ltm.ProfileHttpProxyType.REVERSE
    assert http.request_chunking == ltm.ProfileHttpRequestChunking.PRESERVE
    links: ltm.ProfileHttpLinks = http.links
    # This file has the parent of the HTTP profile, and the view has it too.
    parent = links.defaults_from
    assert parent.reason is None and parent.get().name == "/Common/http"
    print(
        f"HTTP: {http.proxy_type}, request chunking {http.request_chunking}; "
        f"parent {parent.name} loaded"
    )


def inspect_http2(http2: ltm.ProfileHttp2) -> None:
    assert http2.activation_modes == (ltm.ProfileHttp2ActivationModes.ALPN,)
    assert http2.concurrent_streams_per_connection == 24
    links: ltm.ProfileHttp2Links = http2.links
    parent = links.defaults_from
    # The file does not have the parent of the HTTP/2 profile. The link gives its name and tells
    # that it is not loaded.
    assert parent.name == "/Common/http2" and parent.reason == "not-loaded"
    modes = ", ".join(map(str, http2.activation_modes))
    print(
        f"HTTP/2: {modes}, {http2.concurrent_streams_per_connection} streams; "
        f"parent {parent.name} {parent.reason}"
    )


def inspect_attachment(device: Device) -> None:
    name = "/Common/edge-listener"
    path = "/Common/edge-h2"
    # Load the virtual server without its profiles. The attachment tells on which side the profile
    # works.
    shallow = device.load(ltm.Virtual, name).get(ltm.Virtual, name)
    assert shallow is not None
    attachment = shallow.links.profiles[path]
    assert isinstance(attachment, ltm.VirtualProfile)
    assert attachment.context == ltm.VirtualProfileContext.CLIENTSIDE
    links: ltm.VirtualProfileLinks = attachment.links
    assert links.profile.name == path and links.profile.reason == "not-loaded"
    print(f"Attachment {attachment.name}: {attachment.context}; {links.profile.reason}")

    # Follow the link of the attachment to read the profile itself.
    loaded = device.load(ltm.Virtual, name, follow=["profiles"]).get(ltm.Virtual, name)
    assert loaded is not None
    resolved = loaded.links.profiles[path]
    assert resolved.context == attachment.context
    profile = resolved.links.profile.get()
    assert isinstance(profile, ltm.ProfileHttp2) and profile.name == path
    print(f"Followed attachment: {profile.name}, {type(profile).__name__}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--attachments", action="store_true", help="inspect scoped attachment link evidence")
    args = parser.parse_args()
    with TemporaryDirectory() as directory:
        path = Path(directory) / "profiles.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            if args.attachments:
                inspect_attachment(device)
            else:
                http, http2 = read_profiles(device)
                inspect_http(http)
                inspect_http2(http2)
