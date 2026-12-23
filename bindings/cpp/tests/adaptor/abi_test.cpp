// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Opens the first object of the library, for bindings/tests/test_abi_version.py.

#include "cpp/bigip/control.hpp"

#include <iostream>

int main() {
    try {
        static_cast<void>(bigip::FixtureDevice::pool("/Common/web", {}));
    } catch (const bigip::error &error) {
        std::cerr << error.code_text() << ": " << error.message() << '\n';
        return 1;
    }
}
