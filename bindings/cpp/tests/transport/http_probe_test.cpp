// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#include <cassert>
#include <chrono>
#include <iostream>

namespace http = bigip::transport::http;

static void refused(const http::Request &request, std::string_view code) {
    try {
        static_cast<void>(http::observe(request));
        assert(false);
    } catch (const bigip::error &error) {
        assert(error.code_text() == code);
    }
}

int main(int argc, char **argv) {
    assert(argc == 3);
    http::Request request;
    request.vantage = "fixture";
    request.scope_revision = "scope-v1";
    request.endpoint = argv[1];
    request.authority = "localhost";
    request.resource = "/health?view=short";
    request.http_host = "service.test";
    request.trust = http::Tls{argv[2], std::nullopt};
    request.timeout = std::chrono::milliseconds(2500);
    const auto value = http::observe(request);
    assert(value.vantage == "fixture" && value.scope_revision == "scope-v1");
    assert(value.endpoint == argv[1] && value.peer == argv[1]);
    assert(value.authority == "localhost" && value.resource == "/health?view=short");
    assert(value.http_host == "service.test" && value.local.has_value());
    assert(value.status == 302 && value.method == http::Method::head);
    assert(value.requested_protocol == http::Protocol::http11);
    assert(value.observed_protocol == http::Protocol::http11);
    assert(value.started_at.seconds > 0 && value.headers_elapsed.seconds < 3);
    const auto &trust = std::get<http::Verified>(value.trust);
    assert(trust.name == "localhost" && trust.roots_sha256.has_value());
    bool timing = false;
    for (const auto &[name, header] : value.headers) {
        assert(name != "set-cookie" && name != "location");
        if (name == "server-timing") {
            assert(header == "backend;dur=2");
            timing = true;
        }
    }
    assert(timing);

    auto changed = request;
    auto wrong = trust.leaf_sha256;
    wrong[0] ^= 1;
    std::get<http::Tls>(changed.trust).leaf_sha256 = wrong;
    refused(changed, "bigip.http.probe-leaf");
    changed = request;
    changed.authority = "other.test";
    refused(changed, "bigip.http.probe-tls");
    changed.protocol = static_cast<http::Protocol>(0);
    refused(changed, "bigip.c.argument");
    changed = request;
    changed.resource = "//service.test";
    refused(changed, "bigip.http.probe-argument");

    std::cout.write(reinterpret_cast<const char *>(trust.leaf_sha256.data()), 32);
    std::cout.write(reinterpret_cast<const char *>(trust.roots_sha256->data()), 32);
}
