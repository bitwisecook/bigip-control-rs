# SPDX-License-Identifier: MIT

"""Read saved LTM profile attachments and follow them to typed settings."""

from pathlib import Path
from tempfile import TemporaryDirectory

from bigip_control import Adaptor, ArchiveDriver, Connection, Device
from bigip_control.model import ltm

CONFIGURATION = """
ltm profile one-connect /Common/reviewReuse {
    max-reuse 16
    max-age 300
}
ltm profile fastl4 /Common/reviewFastFlow {
    idle-timeout 90
    pva-acceleration none
}
ltm profile http-compression /Common/reviewCompress {
    min-size 512
    gzip-level 4
}
ltm profile websocket /Common/reviewSocket {
    window-bits 15
    compress-mode typed
}
ltm virtual /Common/reviewFastListener {
    destination /Common/192.0.2.90:443
    ip-protocol tcp
    profiles {
        /Common/reviewFastFlow { context all }
    }
}
ltm virtual /Common/reviewWebListener {
    destination /Common/192.0.2.91:443
    ip-protocol tcp
    profiles {
        /Common/http { context all }
        /Common/tcp { context all }
        /Common/reviewReuse { context all }
        /Common/reviewCompress { context all }
        /Common/reviewSocket { context clientside }
    }
}
"""


def load_listener(device: Device, name: str) -> tuple[ltm.Virtual, ltm.Virtual]:
    key = device.key(ltm.Virtual, name)
    # Load the virtual server two times: first without its profiles, and then with them.
    shallow_view = device.load(keys=[key])
    followed_view = device.load(keys=[key], follow=["profiles"])
    before = shallow_view.get(key)
    followed = followed_view.get(key)
    assert isinstance(before, ltm.Virtual) and isinstance(followed, ltm.Virtual)
    return before, followed


def read_attachment_target(
    before: ltm.Virtual, followed: ltm.Virtual, path: str, context: str
) -> object | None:
    attachment = before.links.profiles[path]
    assert isinstance(attachment, ltm.VirtualProfile) and str(attachment.context) == context
    # The first view has the name of the profile, but not the profile itself.
    link = attachment.links.profile
    assert link.name == path and link.reason == "not-loaded"
    loaded = followed.links.profiles[path]
    assert loaded.context == attachment.context and loaded.links.profile.reason is None
    # The second view followed the link, so it gives the profile with its own class.
    target = loaded.links.profile.get()
    print(f"Attachment {before.name}: {path}, context {attachment.context}; {link.reason} before follow")
    return target


def inspect_oneconnect(before: ltm.Virtual, followed: ltm.Virtual) -> None:
    # The OneConnect profile tells how many requests can use one server connection.
    reuse = read_attachment_target(before, followed, "/Common/reviewReuse", "all")
    assert isinstance(reuse, ltm.ProfileOneConnect)
    assert (reuse.max_reuse, reuse.max_age) == (16, 300)
    print(f"OneConnect: max reuse {reuse.max_reuse}, max age {reuse.max_age}")


def inspect_fastl4(before: ltm.Virtual, followed: ltm.Virtual) -> None:
    # The FastL4 profile sets the idle timeout and the use of the hardware.
    flow = read_attachment_target(before, followed, "/Common/reviewFastFlow", "all")
    assert isinstance(flow, ltm.ProfileFastl4)
    assert flow.idle_timeout == 90 and flow.pva_acceleration == ltm.ProfileFastl4PvaAcceleration.NONE
    print(f"FastL4: idle timeout {flow.idle_timeout}, PVA acceleration {flow.pva_acceleration}")


def inspect_compression(before: ltm.Virtual, followed: ltm.Virtual) -> None:
    # The compression profile sets the smallest response that the device compresses.
    compress = read_attachment_target(before, followed, "/Common/reviewCompress", "all")
    assert isinstance(compress, ltm.ProfileHttpCompression)
    assert (compress.min_size, compress.gzip_level) == (512, 4)
    print(f"HTTP compression: minimum size {compress.min_size}, gzip level {compress.gzip_level}")


def inspect_websocket(before: ltm.Virtual, followed: ltm.Virtual) -> None:
    # The WebSocket profile is on the client side only.
    socket = read_attachment_target(before, followed, "/Common/reviewSocket", "clientside")
    assert isinstance(socket, ltm.ProfileWebsocket)
    assert socket.window_bits == 15 and socket.compress_mode == ltm.ProfileWebsocketCompressMode.TYPED
    print(f"WebSocket: window bits {socket.window_bits}, compression mode {socket.compress_mode}")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        path = Path(directory) / "profile-attachments.scf"
        path.write_text(CONFIGURATION, encoding="utf-8")
        # Open the saved configuration as a device. The program connects to no BIG-IP and changes nothing.
        driver = ArchiveDriver(Connection.file(str(path)), format="scf")
        with Adaptor.open({"archive": driver}) as adaptor:
            device = adaptor.device("archive")
            inspect_fastl4(*load_listener(device, "/Common/reviewFastListener"))
            web_views = load_listener(device, "/Common/reviewWebListener")
            inspect_oneconnect(*web_views)
            inspect_compression(*web_views)
            inspect_websocket(*web_views)
