// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#include <iostream>
#include <sstream>

int main() {
    try {
        for (std::string line; std::getline(std::cin, line);) {
            std::istringstream input(line);
            std::string route;
            std::getline(input, route, '\t');
            std::vector<std::string> parameters;
            for (std::string parameter; std::getline(input, parameter, '\t');) {
                parameters.push_back(parameter);
            }
            std::cout << bigip::rest_request_target(route, parameters) << '\n';
        }
        return std::cin.bad() ? 1 : 0;
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
