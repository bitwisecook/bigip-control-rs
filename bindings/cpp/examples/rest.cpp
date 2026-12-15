// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#include <cstdlib>
#include <iostream>

static std::string_view required_env(const char *key) {
    const auto *value = std::getenv(key);
    if (!value || !*value) throw std::invalid_argument(key);
    return value;
}

static std::uint16_t rest_port() {
    const auto *text = std::getenv("BIGIP_REST_PORT");
    if (!text) return 443;
    std::size_t end{};
    const auto port = std::stoi(text, &end);
    if (port < 1 || port > 65535 || text[end]) throw std::invalid_argument("Invalid BIGIP_REST_PORT");
    return static_cast<std::uint16_t>(port);
}

static void print(std::string_view method, const bigip::RestResponse &reply) {
    const auto body = reply.body();
    std::cout << method << ' ' << reply.status() << ' ' << body.size() << '\n';
    for (const auto &[name, value] : reply.headers()) std::cout << name << ": " << value << '\n';
    if (!body.empty()) {
        std::cout.write(reinterpret_cast<const char *>(body.data()), static_cast<std::streamsize>(body.size()));
        std::cout << '\n';
    }
}

int main(int argc, char **argv) {
    try {
        using bigip::RestMethod;
        const auto host = required_env("BIGIP_HOST");
        const bool fixture = std::getenv("BIGIP_REST_TEST_INSECURE") && host == "127.0.0.1";
        const bigip::ReadSession session(bigip::RestOptions{
            host, required_env("BIGIP_USERNAME"), required_env("BIGIP_PASSWORD"),
            rest_port(), fixture
        });
        const auto key = argc > 1 ? argv[1] : "/Common/checkout";
        const std::string_view list = "/mgmt/tm/ltm/virtual";
        const std::string_view item = "/mgmt/tm/ltm/virtual/{resource-id}";
        print("GET", session.inspect(RestMethod::get, list,
            {}, {{"$select", "name,partition,destination,pool"}, {"$top", "10"}}));
        const std::vector<std::string> parameters{key};
        print("GET", session.inspect(RestMethod::get, item, parameters));
        print("HEAD", session.inspect(RestMethod::head, list));
        print("HEAD", session.inspect(RestMethod::head, item, {key}));
        print("OPTIONS", session.inspect(RestMethod::options, list));
        print("OPTIONS", session.inspect(RestMethod::options, item, {key}));
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
