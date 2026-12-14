// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "../cpp/bigip.hpp"

#include <fstream>
#include <iostream>
#include <iterator>

int main(int argc, char **argv) {
    try {
        for (int i = 1; i < argc; ++i) {
            std::ifstream file(argv[i], std::ios::binary);
            if (!file) {
                throw std::runtime_error(std::string("open ") + argv[i]);
            }
            const std::string request(
                (std::istreambuf_iterator<char>(file)), std::istreambuf_iterator<char>());
            std::cout << bigip::invoke(request);
        }
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
