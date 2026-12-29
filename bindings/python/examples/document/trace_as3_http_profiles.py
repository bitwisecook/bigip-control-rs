# SPDX-License-Identifier: MIT

"""Inspect declared HTTP profiles for both sides of an AS3 HTTPS service."""

import argparse
import json
from pathlib import Path

from bigip_control.document import DeviceLink, as3


def read_http_profile(service: as3.ServiceHttps) -> None:
    profile = service.profile_http
    assert isinstance(profile, as3.HttpProfile)
    assert profile.request_chunking == as3.HttpProfileRequestChunking.PRESERVE
    assert profile.max_requests == 64 and profile.server_header_value == "example-gateway"
    print(f"HTTP: chunking {profile.request_chunking}, max requests {profile.max_requests}, server header {profile.server_header_value}")


def read_reverse_profile(service: as3.ServiceHttps) -> None:
    reverse = service.profile_http
    assert isinstance(reverse, as3.HttpProfileReverse)
    assert reverse.proxy_type == as3.HttpProfileProxyType.REVERSE
    assert reverse.node.path == "/shop/web/httpSettings"
    print(f"HTTP proxy mode: {reverse.proxy_type}, declared profile {reverse.node.path}")


def read_http2_pair(service: as3.ServiceHttps) -> as3.Http2Profile:
    pair = service.profile_http2
    assert isinstance(pair, as3.ServiceHttpsProfileHttp2)
    ingress = pair.ingress
    egress = pair.egress
    assert isinstance(ingress, as3.Http2Profile) and ingress.node.path == "/shop/web/http2Settings"
    assert isinstance(egress, DeviceLink) and egress.path == "/Common/http2"
    assert egress.kinds == ("ltm/profile/http2",)
    print(f"HTTP/2 ingress: {ingress.node.path}; existing egress reference: {egress.path}")
    return ingress


def read_http2_profile(profile: as3.Http2Profile) -> None:
    assert profile.activation_mode == as3.Http2ProfileActivationMode.ALPN
    assert profile.concurrent_streams_per_connection == 32
    assert profile.connection_idle_timeout == 120
    print(
        f"HTTP/2: activation {profile.activation_mode}, streams {profile.concurrent_streams_per_connection}, "
        f"idle timeout {profile.connection_idle_timeout} s"
    )


def trace_http_profiles(source: Path) -> None:
    data = json.loads(source.read_text(encoding="utf-8"))
    data["controls"].pop("archiveTimestamp")
    web = data["shop"]["web"]
    web["httpSettings"] = {
        "class": "HTTP_Profile",
        "proxyType": "reverse",
        "requestChunking": "preserve",
        "maxRequests": 64,
        "serverHeaderValue": "example-gateway",
    }
    web["http2Settings"] = {
        "class": "HTTP2_Profile",
        "activationMode": "alpn",
        "concurrentStreamsPerConnection": 32,
        "connectionIdleTimeout": 120,
    }
    web["service"]["profileHTTP"] = {"use": "httpSettings"}
    web["service"]["profileHTTP2"] = {
        "ingress": {"use": "http2Settings"},
        "egress": {"bigip": "/Common/http2"},
    }
    document = as3.parse(data, as3.Adc)
    assert not document.findings
    service = document.at("/shop/web/service")
    assert isinstance(service, as3.ServiceHttps)
    read_http_profile(service)
    read_reverse_profile(service)
    read_http2_profile(read_http2_pair(service))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("declaration", type=Path, help="the checked-in fixtures/documents/as3.json fixture")
    trace_http_profiles(parser.parse_args().declaration)
