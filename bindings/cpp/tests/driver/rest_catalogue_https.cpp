// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#include <cstdlib>
#include <iostream>
#include <sstream>

int main() {
    try {
        const auto *setting = std::getenv("BIGIP_REST_FIXTURE_PORT");
        if (!setting) return 1;
        const auto driver = bigip::Driver::rest(
            bigip::transport::Connection::https(std::string("127.0.0.1:") + setting, "reader", false));
        auto providers = bigip::Providers::in_memory();
        providers.credentials([](std::string_view, std::string_view) { return bigip::SecretValue("fixture"); });
        for (std::string line; std::getline(std::cin, line);) {
            std::istringstream input(line);
            std::string probe, verb, route;
            std::getline(input, probe, '\t');
            std::getline(input, verb, '\t');
            std::getline(input, route, '\t');
            std::vector<std::string> parameters;
            for (std::string parameter; std::getline(input, parameter, '\t');) parameters.push_back(parameter);
            using bigip::RestMethod;
            const auto method = verb == "GET" ? RestMethod::get : verb == "HEAD" ? RestMethod::head : RestMethod::options;
            const std::vector<std::pair<std::string, std::string>> query{
                {"$select", "fullPath,generation"}, {"name", "a & b"}, {"probe", probe}
            };
            const auto response = driver.inspect(method, route, parameters, query, {&providers});
            const bool head = method == RestMethod::head;
            const auto body = head ? std::vector<std::uint8_t>{} : std::vector<std::uint8_t>{' ', 0, 255, '\n'};
            std::vector<std::string> headers;
            for (const auto& [key, value] : response.headers()) {
                if (key == "x-fixture") headers.push_back(value);
            }
            if (response.status() != (head ? 403 : 200) || response.body() != body ||
                headers != std::vector<std::string>{"first", "second"}) {
                throw std::runtime_error(verb + " " + route + ": unexpected response");
            }
            std::cout << probe << '\n';
        }
        return std::cin.bad() ? 1 : 0;
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
