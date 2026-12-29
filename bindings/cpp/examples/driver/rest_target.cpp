// SPDX-License-Identifier: MIT

// Make the target of an iControl REST request from a template, its keys and its query.
//
// The program does not connect to a device.
//
//   ./rest_target /Common/app/pool

#include "cpp/bigip.hpp"

#include <iostream>

int main(int argc, char **argv) {
    try {
        // The keys are full paths. A member with an IPv6 address has a point before the port.
        const std::vector<std::string_view> parameters{
            argc > 1 ? argv[1] : "/Common/app/pool", "/Common/2001:db8::1%7.443",
        };

        // Show the target. The library changes each "/" of a path to "~", and escapes the query.
        std::cout << bigip::rest_request_target(
            "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}",
            parameters,
            {{"$select", "fullPath,generation"}, {"name", "a & b"}}) << '\n';
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
