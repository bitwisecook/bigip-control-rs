// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The typed values of database variables, over fixtures/variables/backup.ucs.

#include "cpp/bigip.hpp"
#include "cpp/bigip/model/sys.hpp"

#undef NDEBUG
#include <cassert>
#include <iostream>
#include <limits>
#include <string>
#include <variant>
#include <vector>

using bigip::model::OutsideRange;
using bigip::model::VariableRange;
using bigip::model::VariableValue;
using Db = bigip::model::sys::Db;

static void each_value_has_its_own_type(const bigip::View &view) {
    struct Case {
        const char *name;
        VariableValue value, initial;
    };
    const Case cases[] = {
        {"lab.switch", true, false},
        {"lab.color", std::string("green"), std::string("blue")},
        {"lab.count", OutsideRange{"17"}, std::int64_t(-1)},
        {"lab.large", std::int64_t(7), std::numeric_limits<std::uint64_t>::max()},
        {"lab.address", bigip::parse_address("192.0.2.1%2"), std::monostate()},
    };
    for (const auto &[name, value, initial] : cases) {
        const auto variable = view.at<Db>(name);
        assert(variable.typed_value() == value);
        assert(variable.typed_default() == initial);
    }
}

static void the_device_gives_the_range(const bigip::View &view) {
    const auto color = view.at<Db>("lab.color").permits();
    assert(color.type == VariableRange::Type::words && color.text == "one of blue, green");
    assert((color.words == std::vector<std::string>{"blue", "green"}));
    const auto count = view.at<Db>("lab.count").permits();
    assert(count.type == VariableRange::Type::integer);
    assert(count.min == VariableRange::Limit(std::int64_t(-1)) && count.max == VariableRange::Limit(std::int64_t(16)));
    assert(!view.at<Db>("lab.large").permits().max);
}

static void a_secret_gives_only_its_range(const bigip::View &view) {
    const auto secret = view.at<Db>("lab.password");
    assert(secret.permits().type == VariableRange::Type::text);
    bool refused = false;
    try {
        (void)secret.typed_value();
    } catch (const bigip::error &error) {
        refused = std::string(error.message()).find("hunter2") == std::string::npos;
    }
    assert(refused);
}

int main(int, char **argv) {
    bigip::ArchiveOptions options;
    options.format = "ucs";
    bigip::Drivers drivers;
    drivers.add("saved", bigip::Driver::archive(bigip::transport::Connection::file(argv[1]), options));
    const auto view = bigip::Adaptor::open(drivers).device("saved").load<Db>();
    each_value_has_its_own_type(view);
    the_device_gives_the_range(view);
    a_secret_gives_only_its_range(view);
    std::cout << "variables: ok\n";
}
