// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#include <iostream>

int main(int argc, char **argv) {
    try {
        const std::vector<std::string_view> parameters{
            argc > 1 ? argv[1] : "/Common/app/pool", "/Common/2001:db8::1%7.443",
        };
        std::cout << bigip::rest_request_target(
            "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}",
            parameters,
            {{"$select", "fullPath,generation"}, {"name", "a & b"}}) << '\n';
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
