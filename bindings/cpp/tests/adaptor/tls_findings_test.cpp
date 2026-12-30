// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include <cpp/bigip.hpp>

#include <cassert>

namespace tls = bigip::tls;

static bigip::View load(const char *path, const char *format) {
    bigip::ArchiveOptions archive{format};
    bigip::Drivers drivers;
    drivers.add("archive", bigip::Driver::archive(bigip::transport::Connection::file(path), archive));
    auto adaptor = bigip::Adaptor::open(drivers);
    bigip::LoadOptions options;
    options.kinds = {"sys/file/ssl-cert", "ltm/profile/client-ssl", "ltm/profile/server-ssl",
        "ltm/cipher/group", "ltm/cipher/rule"};
    return adaptor.device("archive").load(options);
}

int main(int argc, char **argv) {
    assert(argc == 3);
    const auto report = tls::certificate_findings(load(argv[1], "ucs"));
    assert(report.certificates.size() == 4 && report.unread.empty());
    const auto &leaf = report.certificates.at(1);
    const auto &issuer = report.certificates.at(2);
    assert(leaf.path == "/Common/www.crt" && leaf.position == 1);
    assert(leaf.subject == "CN=www.example.test,O=Example,C=AU");
    assert(leaf.expires.seconds == 1804895999 && leaf.key.algorithm == "ec");
    assert(leaf.key.bits == 256 && leaf.key.curve == "prime256v1");
    assert(issuer.path == leaf.path && issuer.position == 2 && !issuer.key.curve);

    const auto saved = tls::certificate_findings(load(argv[2], "scf"));
    assert(saved.certificates.empty() && saved.unread.size() == 3);
    assert(saved.unread.at(1).path == "/Common/www.crt" && !saved.unread.at(1).reason.empty());

    const auto profiles = tls::ssl_profile_findings(load(argv[2], "scf"));
    assert(profiles.size() == 5 && profiles.at(0).side == tls::SslSide::clientside);
    assert(std::get<tls::CipherSuites>(*profiles.at(0).ciphers).value == "ECDHE:!RC4");
    assert(std::get<tls::CipherGroup>(*profiles.at(1).ciphers).path == "/Common/pqc");
    assert(profiles.at(1).post_quantum_groups.value() == std::vector<std::string>{"X25519MLKEM768"});
    assert(std::get<tls::CipherGroup>(*profiles.at(2).ciphers).path == "/Common/pqc");
    assert(profiles.at(2).post_quantum_groups->empty());
    assert(!profiles.at(3).ciphers && !profiles.at(3).post_quantum_groups);
    assert(profiles.at(4).side == tls::SslSide::serverside);
    assert(std::get<tls::CipherGroup>(*profiles.at(4).ciphers).path == "/Common/f5-default");
}
