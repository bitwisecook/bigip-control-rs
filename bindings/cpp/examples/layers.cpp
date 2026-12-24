// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Send requests of the binding protocol to the bigip-control-bridge program, and show the replies.
//
// Each argument is a file with one JSON request. The program does not connect to a device.
//
//   ./layers request.json

#include "cpp/bigip.hpp"

#include <fstream>
#include <iostream>
#include <iterator>

int main(int argc, char **argv) {
    try {
        for (int i = 1; i < argc; ++i) {
            // Read the request from its file.
            std::ifstream file(argv[i], std::ios::binary);
            if (!file) {
                throw std::runtime_error(std::string("open ") + argv[i]);
            }
            const std::string request(
                (std::istreambuf_iterator<char>(file)), std::istreambuf_iterator<char>());
            // Send the request. The reply is JSON, with a result or with an error of the request.
            std::cout << bigip::invoke(request);
        }
    } catch (const std::exception &error) {
        // The bridge program did not start, or it stopped without a reply.
        std::cerr << error.what() << '\n';
        return 1;
    }
}
