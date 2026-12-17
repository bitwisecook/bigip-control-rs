// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#include <charconv>
#include <cstdlib>
#include <iostream>
#include <map>

static std::string_view required_env(const char *key) {
    const auto *value = std::getenv(key);
    if (!value || !*value) throw std::invalid_argument(key);
    return value;
}

static std::uint16_t https_port() {
    const auto *setting = std::getenv("BIGIP_REST_PORT");
    if (!setting) return 443;
    const std::string_view input(setting);
    std::uint16_t port{};
    const auto result = std::from_chars(input.data(), input.data() + input.size(), port);
    if (result.ec != std::errc{} || result.ptr != input.data() + input.size() || port == 0) {
        throw std::invalid_argument("Invalid BIGIP_REST_PORT");
    }
    return port;
}

static bigip::RestMethod inspection_method(std::string_view method) {
    if (method == "GET") return bigip::RestMethod::get;
    if (method == "HEAD") return bigip::RestMethod::head;
    if (method == "OPTIONS") return bigip::RestMethod::options;
    throw std::invalid_argument("Unsupported REST inspection method");
}

int main(int argc, char **argv) try {
    if (argc < 3) {
        throw std::invalid_argument("usage: cpp_inspect_rest GET|HEAD|OPTIONS TEMPLATE [KEY ...] [-- NAME=VALUE ...]");
    }
    const auto method = inspection_method(argv[1]);
    std::vector<std::string_view> keys;
    std::map<std::string_view, std::string_view> query;
    int index = 3;
    for (; index < argc && std::string_view(argv[index]) != "--"; ++index) keys.emplace_back(argv[index]);
    for (++index; index < argc; ++index) {
        const std::string_view argument(argv[index]);
        const auto equals = argument.find('=');
        if (equals == 0 || equals == std::string_view::npos ||
            !query.emplace(argument.substr(0, equals), argument.substr(equals + 1)).second) {
            throw std::invalid_argument("Supply each query argument once as NAME=VALUE");
        }
    }
    const auto host = required_env("BIGIP_HOST");
    const auto *insecure = std::getenv("BIGIP_REST_TEST_INSECURE");
    const bigip::ReadSession session(bigip::RestOptions{
        host, required_env("BIGIP_USERNAME"), required_env("BIGIP_PASSWORD"), https_port(),
        host == "127.0.0.1" && insecure && std::string_view(insecure) == "1"
    });
    const auto reply = session.inspect(method, argv[2], keys, query);
    std::cout << "HTTP " << reply.status() << '\n';
    for (const auto &[name, value] : reply.headers()) std::cout << name << ": " << value << '\n';
    std::cout << '\n';
    const auto body = reply.body();
    if (!body.empty()) {
        std::cout.write(reinterpret_cast<const char *>(body.data()), static_cast<std::streamsize>(body.size()));
    }
    return std::cout ? EXIT_SUCCESS : EXIT_FAILURE;
} catch (const std::exception &error) {
    std::cerr << error.what() << '\n';
    return EXIT_FAILURE;
}
