// SPDX-License-Identifier: MIT

// Reads the description of a pool through tmsh, and changes it.

#include "cpp/bigip.hpp"

#include <cstdlib>
#include <iostream>

static std::string setting(const char *name, const char *fallback = nullptr) {
    const auto *value = std::getenv(name);
    if (value && *value) return value;
    if (!fallback) throw std::invalid_argument(std::string("Set ") + name);
    return fallback;
}

static bigip::TmshWriter open_device() {
    const auto host = setting("BIGIP_HOST"), username = setting("BIGIP_USERNAME"), password = setting("BIGIP_PASSWORD");
    if (setting("BIGIP_TMSH_TRANSPORT", "ssh") == "rest") {
        const bool insecure = host == "127.0.0.1" && setting("BIGIP_REST_TEST_INSECURE", "0") == "1";
        const auto port = static_cast<std::uint16_t>(std::stoi(setting("BIGIP_REST_PORT", "443")));
        return bigip::TmshWriter(bigip::RestOptions{host, username, password, port, insecure});
    }
    const auto known_hosts = setting("BIGIP_KNOWN_HOSTS");
    const auto port = static_cast<std::uint16_t>(std::stoi(setting("BIGIP_SSH_PORT", "22")));
    return bigip::TmshWriter(bigip::SshOptions{host, username, password, known_hosts, port});
}

static void show(const std::string &pool, const bigip::TmshOutput &output) {
    for (const auto &entry : output.entries.value()) {
        for (const auto &[name, value] : entry.settings) {
            if (name == "description") std::cout << pool << " has description " << value << '\n';
        }
    }
}

int main(int argc, char **argv) {
    if (argc != 3) {
        std::cerr << "usage: tmsh_change POOL DESCRIPTION\n";
        return 1;
    }
    const std::string pool = argv[1], description = argv[2];
    try {
        const auto device = open_device();
        const auto query = bigip::TmshQuery::list("ltm pool").named(pool);
        show(pool, device.read(query));
        const auto change = bigip::TmshCommand(bigip::TmshVerb::modify, "ltm pool")
                                .named(pool).argument("description").argument(description);
        // The device finds the errors, and changes nothing.
        device.transaction({change}, bigip::TmshMode::validate);
        device.run(change);
        show(pool, device.read(query));
    } catch (const bigip::TmshError &error) {
        std::cerr << (error.delivery() == bigip::TmshDelivery::answered ? "answered" : "not confirmed") << ": "
                  << error.what() << '\n';
        return 1;
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
