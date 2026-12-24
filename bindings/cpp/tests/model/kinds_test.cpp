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
static_assert(std::is_same_v<ltm::Pool::Edit, ltm::PoolEdit>);
static_assert(std::is_same_v<decltype(std::declval<ltm::Pool &>().description()), std::optional<std::string>>);
static_assert(std::is_base_of_v<std::out_of_range, bigip::not_loaded_error>);

struct Opened {
    bigip::FixtureDevice fixture;
    bigip::Device device;
};

static Opened opened() {
    auto fixture = bigip::FixtureDevice::pool(POOL, {{WEB1, 2}, {WEB2, 3}});
    bigip::Drivers drivers;
    drivers.add("east-a", bigip::Driver::rest(bigip::transport::Connection::fixture(fixture)));
    auto device = bigip::Adaptor::open(drivers).device("east-a");
    return {std::move(fixture), std::move(device)};
}

static void a_class_reads_typed_fields() {
    const auto o = opened();
    const auto view = o.device.load(ltm::Pool::named(POOL));
    const auto checkout = view.at<ltm::Pool>(POOL);
    assert(checkout.name() == POOL && checkout.ref().kind() == ltm::Pool::kind);
    assert(checkout.load_balancing_mode().value() == ltm::PoolLoadBalancingMode::round_robin);
    assert(!checkout.description());
    const auto members = checkout.members();
    assert(members.size() == 2 && members[0].name() == WEB1 && members[1].name() == WEB2);
    std::int64_t ratios = 0;
    for (const auto &member : checkout.members()) ratios += *member.ratio();
    assert(ratios == 5);
    const auto member = members.at(WEB1);
    assert(member.ratio() == 2 && !member.endpoint());
    assert(member.node().name() == "/P/web1" && !members.find("/P/web3:8443"));
    assert(checkout == view.at(ltm::Pool::named(POOL)) && *member.parent() == checkout);
    assert(view.objects().at(0).as<ltm::Pool>() == checkout && !view.objects().at(0).as<ltm::Virtual>());
}

static ltm::Pool pool_without_its_view() {
    return opened().device.load(ltm::Pool::named(POOL)).at<ltm::Pool>(POOL);
}

static void an_object_keeps_its_view() {
    const auto pool = pool_without_its_view();
    const auto members = pool_without_its_view().members();
    assert(pool.members().size() == 2 && members[1].ratio() == 3);
}

static void a_field_that_the_load_did_not_read_throws_not_empty() {
    const auto o = opened();
    const auto checkout = o.device.load(ltm::Pool::named(POOL)).at<ltm::Pool>(POOL);
    assert(checkout.field_state("traffic-acceleration-status") == bigip::FieldState::unread);
    try {
        (void) checkout.traffic_acceleration_status();
        assert(false);
    } catch (const bigip::not_loaded_error &error) {
        assert(error.code_text() == "bigip.view.not-loaded");
    }
}

static void a_class_refuses_an_observation_or_a_key_of_another_kind() {
    const auto o = opened();
    const auto view = o.device.load(ltm::Pool::named(POOL));
    try {
        const ltm::Virtual wrong(view, *view.begin());
        assert(false);
    } catch (const bigip::invalid_error &) {
    }
    auto tx = o.device.transaction();
    try {
        const ltm::VirtualEdit wrong(tx, ltm::Pool::named(POOL));
        assert(false);
    } catch (const bigip::invalid_error &) {
    }
    try {
        tx.edit<ltm::Virtual>("/P/web").fallback_persistence(ltm::Pool::named(POOL));
        assert(false);
    } catch (const bigip::invalid_error &error) {
        assert(error.message().find("not ltm/pool") != std::string::npos);
    }
}

static void an_edit_class_sets_and_clears_through_the_transaction() {
    const auto o = opened();
    const auto checkout = o.device.load(ltm::Pool::named(POOL)).at<ltm::Pool>(POOL);
    auto tx = o.device.transaction();
    const auto edit = tx.edit(checkout);
    edit.members()["web1:8443"].ratio(7);
    edit.members()[WEB2].clear_ratio();
    assert(tx.commit().committed());
    assert(o.fixture.ratio(POOL, WEB1) == 7);
    assert(o.fixture.ratio(POOL, WEB2) == 1);
}

static void an_edit_takes_typed_values() {
    // The fixture device writes only members, so this checks the preview.
    const auto o = opened();
    auto tx = o.device.transaction();
    using bigip::model::MonitorRule;
    const auto http = ltm::MonitorHttp::named("/Common/http");
    tx.edit<ltm::Pool>(POOL).description("checkout").monitor(MonitorRule::all_of({http, http}));
    tx.load();
    const auto preview = tx.preview();
    const auto changes = preview.changes();
    assert(changes.size() == 2 && changes[0].path == std::vector<std::string_view>{"description"});
    assert(changes[1].value == bigip::Value("/Common/http and /Common/http"));
    assert(MonitorRule::at_least(1, {http}).minimum() == 1U && !MonitorRule::all_of({http}).minimum());
}

static void a_word_converts_to_its_enum() {
    using Word = bigip::model::Word<ltm::PoolMinUpMembersAction>;
    const Word word("restart-all");
    switch (word) {
    case ltm::PoolMinUpMembersAction::restart_all: break;
    default: assert(false);
    }
    assert(word.known() && word == ltm::PoolMinUpMembersAction::restart_all && Word(ltm::PoolMinUpMembersAction::restart_all).text() == "restart-all");
    const Word newer("from-a-later-version");
    assert(!newer.known() && newer == ltm::PoolMinUpMembersAction::unrecognised && newer.text() == "from-a-later-version");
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
    a_class_reads_typed_fields();
    an_object_keeps_its_view();
    a_field_that_the_load_did_not_read_throws_not_empty();
    a_class_refuses_an_observation_or_a_key_of_another_kind();
    an_edit_class_sets_and_clears_through_the_transaction();
    an_edit_takes_typed_values();
    a_word_converts_to_its_enum();
    assert(bigip::model::catalogue.substr(0, 7) == "sha256:");
    endpoints_are_equal_by_their_parts();
    std::cout << "c++ model kinds: ok\n";
    return 0;
}
