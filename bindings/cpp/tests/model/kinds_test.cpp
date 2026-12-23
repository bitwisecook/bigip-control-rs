// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The generated headers of the model, over the fixture device. It mirrors
// bindings/python/tests/model/test_kinds.py.

#include "cpp/bigip.hpp"
#include "cpp/bigip/model/catalogue.hpp"

#undef NDEBUG
#include <cassert>
#include <iostream>
#include <string>
#include <type_traits>
#include <unordered_set>
#include <utility>
#include <vector>

namespace ltm = bigip::model::ltm;

static const std::string POOL = "/P/checkout";
static const std::string WEB1 = "/P/web1:8443";
static const std::string WEB2 = "/P/web2:8443";

// A field that the device sets has no edit.
template <typename T, typename = void>
struct has_fw_active : std::false_type {};
template <typename T>
struct has_fw_active<T, std::void_t<decltype(std::declval<T &>().fw_active())>> : std::true_type {};
static_assert(has_fw_active<ltm::Virtual>::value && !has_fw_active<ltm::VirtualEdit>::value);
template <typename T, typename = void>
struct has_clear_mode : std::false_type {};
template <typename T>
struct has_clear_mode<T, std::void_t<decltype(std::declval<T &>().clear_load_balancing_mode())>> : std::true_type {};
static_assert(has_clear_mode<ltm::PoolEdit>::value && !has_clear_mode<ltm::Pool>::value);
static_assert(ltm::Pool::kind == "ltm/pool" && ltm::PoolEdit::kind == "ltm/pool");
static_assert(ltm::Pool::access == bigip::model::Access::manage);
static_assert(std::is_same_v<decltype(std::declval<ltm::Pool &>().description()), std::optional<std::string>>);
static_assert(std::is_base_of_v<std::out_of_range, bigip::not_loaded_error>);

struct Opened {
    bigip::FixtureDevice fixture;
    bigip::Adaptor adaptor;
    bigip::Device device;
    bigip::Key key;
};

static Opened opened() {
    auto fixture = bigip::FixtureDevice::pool(POOL, {{WEB1, 2}, {WEB2, 3}});
    bigip::Drivers drivers;
    drivers.add("east-a", bigip::Driver::rest(bigip::transport::Connection::fixture(fixture)));
    auto adaptor = bigip::Adaptor::open(drivers);
    auto device = adaptor.device("east-a");
    auto key = device.key(ltm::Pool::kind, POOL);
    return {std::move(fixture), std::move(adaptor), std::move(device), std::move(key)};
}

static void a_class_reads_typed_fields_of_an_observation() {
    const auto o = opened();
    const auto view = o.device.load(o.key);
    const ltm::Pool checkout(view.at(o.key));
    assert(checkout.name() == POOL);
    assert(checkout.load_balancing_mode() == "round-robin");
    assert(!checkout.description());
    const auto members = checkout.members();
    assert(members.size() == 2 && members.begin()->first == WEB1 && members.rbegin()->first == WEB2);
    const auto &member = members.at(WEB1);
    assert(member.ratio() == 2);
    assert(members.at(WEB2).ratio() == 3);
    assert(member.node() == "/P/web1");
    assert(checkout == ltm::Pool(view.at(o.key)));
}

static void a_field_that_the_load_did_not_read_throws_not_empty() {
    const auto o = opened();
    const auto view = o.device.load(o.key);
    const ltm::Pool checkout(view.at(o.key));
    assert(checkout.field_state("traffic-acceleration-status") == bigip::FieldState::unread);
    try {
        (void) checkout.traffic_acceleration_status();
        assert(false);
    } catch (const bigip::not_loaded_error &error) {
        assert(error.code_text() == "bigip.view.not-loaded");
        assert(error.retry() == "refresh");
    }
}

static void a_class_refuses_an_observation_or_a_key_of_another_kind() {
    const auto o = opened();
    const auto view = o.device.load(o.key);
    try {
        const ltm::Virtual wrong(view.at(o.key));
        assert(false);
    } catch (const bigip::invalid_error &) {
    }
    auto tx = o.device.transaction();
    try {
        const ltm::VirtualEdit wrong(tx, o.key);
        assert(false);
    } catch (const bigip::invalid_error &) {
    }
}

static void an_edit_class_sets_and_clears_through_the_transaction() {
    const auto o = opened();
    auto tx = o.device.transaction();
    ltm::PoolEdit edit(tx, o.key);
    edit.members()[WEB1].ratio(7);
    edit.members()[WEB2].clear_ratio();
    assert(tx.commit().committed());
    assert(o.fixture.ratio(POOL, WEB1) == 7);
    assert(o.fixture.ratio(POOL, WEB2) == 1);
}

static void an_edit_of_a_pool_field_is_in_the_preview() {
    // The fixture device writes only members, so this checks the preview.
    const auto o = opened();
    auto tx = o.device.transaction();
    ltm::PoolEdit(tx, o.key).description("checkout");
    tx.load();
    const auto preview = tx.preview();
    const auto changes = preview.changes();
    assert(changes.size() == 1 && changes[0].path == std::vector<std::string_view>{"description"});
}

static void endpoints_are_equal_by_their_parts() {
    struct Case { const char *one, *other; bool equal; };
    for (const auto &[one, other, equal] : std::vector<Case>{
        {"/Common/10.0.0.1%5:any", "/Common/10.0.0.1%5:0", true}, {"[2001:db8:0::1]:443", "2001:db8::1.443", true},
        {"10.0.0.1:443", "10.0.0.1%0:443", false}, {"10.0.0.1:443", "10.0.0.1:80", false},
        {"10.0.0.1:443", "10.0.0.1", false}, {"10.0.0.1:443", "10.0.0.2:443", false},
        {"10.0.0.1:443", "/Common/10.0.0.1:443", false}, {"10.0.0.1:443", "web.example.test:443", false},
    }) {
        assert((bigip::parse_endpoint(one) == bigip::parse_endpoint(other)) == equal);
        const std::unordered_set<bigip::Endpoint> found{bigip::parse_endpoint(one), bigip::parse_endpoint(other)};
        assert(found.size() == (equal ? 1U : 2U));
    }
}

int main() {
    a_class_reads_typed_fields_of_an_observation();
    a_field_that_the_load_did_not_read_throws_not_empty();
    a_class_refuses_an_observation_or_a_key_of_another_kind();
    an_edit_class_sets_and_clears_through_the_transaction();
    an_edit_of_a_pool_field_is_in_the_preview();
    assert(bigip::model::catalogue.substr(0, 7) == "sha256:");
    endpoints_are_equal_by_their_parts();
    std::cout << "c++ model kinds: ok\n";
    return 0;
}
