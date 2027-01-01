// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The front door in C++: an adaptor, a device, a load, and a transaction with its run and outcome,
// over the fixture device.

#include "cpp/bigip.hpp"

#undef NDEBUG
#include <atomic>
#include <cassert>
#include <chrono>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <iterator>
#include <memory>
#include <optional>
#include <sstream>
#include <string>
#include <thread>
#include <tuple>
#include <type_traits>
#include <vector>
#include "../../../tests/encrypted_ucs_fixture.h"

using namespace std::chrono_literals;

static const std::string POOL = "/P/checkout";
static const std::string WEB1 = "/P/web1:8443";
static const std::string WEB2 = "/P/web2:8443";

static_assert(std::is_same_v<bigip::adaptor::Device, bigip::Device>);
static_assert(!std::is_copy_constructible_v<bigip::Adaptor> && std::is_move_constructible_v<bigip::Adaptor>);
static_assert(!std::is_copy_constructible_v<bigip::Transaction> && std::is_move_constructible_v<bigip::Transaction>);
static_assert(!std::is_copy_constructible_v<bigip::Run> && std::is_copy_constructible_v<bigip::View>);
static_assert(!std::is_copy_constructible_v<bigip::Prepared> && std::is_move_constructible_v<bigip::Prepared>);
static_assert(std::is_base_of_v<std::invalid_argument, bigip::invalid_error>);
static_assert(std::is_base_of_v<bigip::error, bigip::invalid_error>);
static_assert(std::is_base_of_v<bigip::conflict_error, bigip::lost_race_error>);
static_assert(std::is_base_of_v<std::system_error, bigip::timeout_error>);
static_assert(std::is_base_of_v<bigip::cancelled_error, bigip::timeout_error>);
static_assert(!std::is_base_of_v<bigip::deadline_error, bigip::cancelled_error>);
static_assert(!std::is_copy_constructible_v<bigip::Call> && std::is_move_constructible_v<bigip::Call>);
static_assert(!std::is_base_of_v<std::system_error, bigip::in_doubt_error>);

static bigip::FixtureDevice fixture() { return bigip::FixtureDevice::pool(POOL, {{WEB1, 2}, {WEB2, 1}}); }

static std::int64_t ratio(const bigip::FixtureDevice &device, const std::string &member) {
    const auto value = device.ratio(POOL, member);
    assert(value);
    return *value;
}

static bigip::Adaptor open_fixture(const bigip::FixtureDevice &device) {
    bigip::Drivers drivers;
    drivers.add("east-a", bigip::Driver::rest(bigip::transport::Connection::fixture(device)));
    return bigip::Adaptor::open(drivers);
}

static bigip::Device device_of(const bigip::Adaptor &adaptor) {
    auto device = adaptor.device("east-a");
    assert(device.authority() == "east-a");
    return device;
}

static void set_ratio(bigip::Transaction &tx, const bigip::Key &pool, const std::string &member, std::int64_t value) {
    tx.set(pool, {"members", member, "ratio"}, value);
}

// Runs a call that must throw an error of the library, and gives the error.
template <typename Error, typename Call>
static Error expect(Call call, const std::string &code) {
    try {
        call();
    } catch (const Error &error) {
        if (error.code_text() != code) {
            std::cerr << "expected " << code << ", got " << error.code_text() << ": " << error.message() << '\n';
            assert(false);
        }
        return error;
    }
    std::cerr << "expected " << code << ", got no error\n";
    assert(false);
    std::abort();
}

static void a_composition_owns_its_drivers() {
    const auto lab = fixture();
    const auto composed = [&] {
        const auto connection = bigip::transport::Connection::fixture(lab);
        const auto rest = bigip::Driver::rest(connection);
        const auto tmsh = bigip::Driver::tmsh(connection);
        return bigip::Driver::ordered({rest, tmsh}).cached(1s, 1024 * 1024);
    }();
    bigip::Drivers drivers;
    drivers.add("east-a", composed);
    const auto adaptor = bigip::Adaptor::open(drivers);
    const auto device = device_of(adaptor);
    const auto pool = device.key("ltm/pool", POOL);
    const auto view = device.load(pool);
    assert(view.at(pool).presence() == bigip::Presence::present);
    bigip::LoadOptions scope;
    scope.keys = {pool};
    assert(device.load_kept(scope, 1s).at(pool).presence() == bigip::Presence::present);
    expect<bigip::invalid_error>([] { (void)bigip::Driver::ordered({}); }, "bigip.c.argument");
    expect<bigip::invalid_error>([&] { (void)composed.cached(-1ms, 1); }, "bigip.c.argument");
}

static void a_load_gives_a_typed_view() {
    const auto lab = fixture();
    const auto adaptor = open_fixture(lab);
    const auto device = device_of(adaptor);
    const auto pool = device.key("ltm/pool", POOL);
    assert(pool.kind() == "ltm/pool" && pool.name() == POOL);

    const auto view = device.load(pool);
    assert(view.size() == 1 && view.authority() == "east-a");
    const auto observed = view.at(pool);
    assert(observed.key() == pool && observed.presence() == bigip::Presence::present);
    assert(observed.source() == "rest");
    const auto mode = observed.field("load-balancing-mode");
    assert(mode && mode->state == bigip::FieldState::known && mode->value.get_if<std::string>());
    assert(observed.part_count() == 2 && observed.part_name(0) == WEB1);
    const auto web1 = observed.part(WEB1);
    assert(web1 && web1->at("ratio").value == bigip::Value(2));
    const auto field = observed.at("members");
    const auto *members = field.value.get_if<bigip::List>();
    assert(members && members->items.size() == 2);
    const auto &first = members->items[0].variant();
    assert(std::visit([](const auto &item) {
        using Item = std::decay_t<decltype(item)>;
        if constexpr (std::is_same_v<Item, std::string>) return item == WEB1;
        else if constexpr (std::is_same_v<Item, bigip::EndpointText>) return item.text == WEB1;
        else return false;
    }, first));
    std::size_t count = 0;
    for (const auto &observation : view) count += observation.key() == pool;
    assert(count == 1);

    const auto error = expect<bigip::invalid_error>([&] { device.load(bigip::LoadOptions{}); }, "bigip.c.argument");
    assert(error.class_name() == "invalid" && !error.retryable());
    assert(error.error_code() == bigip::error_class::invalid);
    try {
        device.key("ltm/no-such-kind", "/P/x");
        assert(false);
    } catch (const bigip::error &) {
    }
}

static void as3_drafting_and_comparison_are_separate() {
    const auto lab = fixture();
    const auto adaptor = open_fixture(lab);
    const auto device = device_of(adaptor);
    const auto document = R"({"class":"ADC","schemaVersion":"3.50.0","Shop":{"class":"Tenant",
        "Web":{"class":"Application","template":"generic"}}})";
    auto draft = device.as3_workload(document, "Shop", "payments", "shop");
    assert(draft.request_id() == "shop" && !draft.run() && !draft.preview().ready());
    expect<bigip::invalid_error>([&] { (void)device.as3_workload(document, "Other", "payments"); }, "bigip.preview.path");
    expect<bigip::invalid_error>([&] { (void)device.as3_workload("{", "Shop", "payments"); }, "bigip.c.argument");
    try {
        draft.compare();
        assert(false);
    } catch (const bigip::error &) {
        assert(lab.writes() == 0 && !draft.run());
    }
}

static void a_transaction_commits_and_reverts() {
    const auto lab = fixture();
    const auto adaptor = open_fixture(lab);
    const auto device = device_of(adaptor);
    const auto pool = device.key("ltm/pool", POOL);
    const auto workload = device.declared_workload(
        R"({"partition":"P","name":"shop","resources":[{"kind":"tm:ltm:pool","properties":{"name":"web"}}]})",
        "payments", "shop");
    assert(workload.request_id() == "shop");
    auto tx = device.transaction("change-1");
    assert(tx.request_id() == "change-1");
    set_ratio(tx, pool, WEB1, 5);
    expect<bigip::invalid_error>([&] { tx.set(pool, {"members", WEB1, "ratio"}, bigip::Value()); },
                                 "bigip.c.argument");

    const auto unread = tx.preview();
    assert(!unread.ready() && unread.blockers().empty());
    assert(unread.json().find(R"("requirements":["ltm pool )" + std::string(POOL) + R"("])") != std::string_view::npos);

    tx.load();
    const auto preview = tx.preview();
    assert(preview.ready() && preview.blockers().empty());
    const auto changes = preview.changes();
    assert(changes.size() == 1);
    const auto &change = changes[0];
    assert(change.classification == "managed_change" && change.key == pool && !change.key.parent());
    assert(change.path.size() == 3 && change.path[1] == WEB1);
    assert(change.before == bigip::Value(2) && change.operation == "set" && change.value == bigip::Value(5));
    assert(preview.digest().size() == 64);
    assert(tx.check().empty());

    assert(!tx.run());
    const auto outcome = tx.commit();
    assert(outcome.committed() && outcome.attempt());
    assert(ratio(lab, WEB1) == 5 && ratio(lab, WEB2) == 1);

    const auto run = tx.run();
    assert(run);
    const auto found = adaptor.run(run->id());
    const auto status = found.status();
    assert(status.state == "committed" && status.id == run->id());
    assert(outcome.run().id() == run->id());

    const auto reverted = outcome.revert();
    assert(reverted.committed() && ratio(lab, WEB1) == 2);
    for (const auto &recovered : adaptor.recover()) assert(recovered.state != "admitted");
}

static void a_named_entry_is_added_or_deleted() {
    const std::string WEB3 = "/P/web3:8443";
    const auto lab = fixture();
    const auto adaptor = open_fixture(lab);
    const auto device = device_of(adaptor);
    const auto pool = device.key("ltm/pool", POOL);
    const auto web3 = pool.part("ltm/pool/members", WEB3);
    assert(web3.kind() == "ltm/pool/members" && web3.name() == WEB3);
    assert(web3.parent() == bigip::KeyView(pool) && !pool.parent());
    const auto twin = device.key("ltm/pool", "/P/other").part("ltm/pool/members", WEB3);
    assert(bigip::KeyView(twin) != web3 && bigip::KeyView(web3) == pool.part("ltm/pool/members", WEB3));

    // The key of a part from a view names the same member.
    const auto view = device.load(pool);
    const auto web1 = view.at(pool).part(WEB1)->key();
    assert(web1 == pool.part("ltm/pool/members", WEB1));
    auto tx = device.transaction("members-1");
    tx.add(web3, {{"ratio", 5}});
    tx.remove(web1);
    tx.load();
    const auto preview = tx.preview();
    const auto changes = preview.changes();
    assert(preview.ready() && changes.size() == 2);
    assert(changes[0].key == web3 && changes[1].key == web1);
    assert(tx.commit().committed());
    assert(ratio(lab, WEB3) == 5 && ratio(lab, WEB2) == 1);
    assert(!device.load(pool).at(pool).part(WEB1));
}

static void edits_converge_pending_and_a_stored_preview() {
    const auto lab = fixture();
    const auto adaptor = open_fixture(lab);
    const auto device = device_of(adaptor);
    const auto pool = device.key("ltm/pool", POOL);

    auto later = device.transaction();
    later.converge(pool, {{"description", bigip::Pending{"the cloud address"}}});
    later.load();
    expect<bigip::error>([&] { later.qualify(); }, "bigip.preview.pending");

    auto planned = device.transaction("plan-1");
    set_ratio(planned, pool, WEB1, 7);
    planned.load();
    const auto stored = planned.stored();
    assert(stored.find("\"digest\"") != std::string::npos);

    const auto other = open_fixture(lab);
    const auto again = device_of(other);
    auto restored = again.restore(stored);
    const auto outcome = restored.commit();
    assert(outcome.committed() && ratio(lab, WEB1) == 7);
    try {
        again.restore(R"({"version":0})");
        assert(false);
    } catch (const bigip::error &) {
    }
}

// A driver of the program: it gives each request to the fixture, and can wait before a write.
class ForwardDriver : public bigip::Exchange {
public:
    ForwardDriver(const bigip::FixtureDevice &device, std::chrono::milliseconds pause, bool verifies)
        : device_(device), pause_(pause), verifies_(verifies) {}

    bigip::RestAnswer send(const bigip::RestMessage &request) override {
        ++calls;
        if (pause_ > 0ms && request.method != "GET") std::this_thread::sleep_for(pause_);
        return device_.answer(request);
    }
    bool verifies_tls() const override { return verifies_; }

    std::atomic<int> calls{0};

private:
    const bigip::FixtureDevice &device_;
    std::chrono::milliseconds pause_;
    bool verifies_;
};

static void a_driver_of_the_program_carries_a_secret() {
    const auto plain = fixture();
    const auto lab = plain.verified();
    lab.add_monitor("/P/probe", 5);
    const auto driver = std::make_shared<ForwardDriver>(lab, 0ms, true);
    int asked = 0;
    auto providers = bigip::Providers::in_memory();
    providers.secrets([&asked](const bigip::SecretLookup &lookup) -> std::optional<bigip::SecretValue> {
        ++asked;
        if (lookup.location != "probe-v1") return std::nullopt;
        return std::string("dummy-one");
    });
    bigip::Drivers drivers;
    drivers.add("east-a", bigip::Driver::rest(bigip::transport::Connection::exchange(driver)));
    const auto adaptor = bigip::Adaptor::open(drivers, providers);
    const auto device = device_of(adaptor);
    const auto probe = device.key("ltm/monitor/http", "/P/probe");

    auto tx = device.transaction();
    tx.secret(probe, {"password"}, bigip::SecretToken{"probe-v1"});
    tx.load();
    const auto preview = tx.preview();
    assert(preview.json().find("dummy") == std::string_view::npos);
    // No record gives the secret that it replaces, so the step has no inverse: the preview says
    // so, and the commit needs an accept.
    const auto steps = preview.irreversible();
    assert(steps.size() == 1 && steps[0].code_text() == "bigip.preview.irreversible");
    assert(steps[0].message().find("password") != std::string::npos);
    assert(steps[0].record().find("/P/probe") != std::string::npos);
    expect<bigip::invalid_error>([&] { tx.commit(); }, "bigip.qualify.irreversible");
    assert(asked == 0 && !lab.has_password("/P/probe"));
    tx.accept_irreversible();
    tx.forbid_irreversible();
    expect<bigip::invalid_error>([&] { tx.commit(); }, "bigip.call.irreversible");

    auto accepted = device.transaction();
    accepted.secret(probe, {"password"}, bigip::SecretToken{"probe-v1"});
    accepted.accept_irreversible();
    const auto outcome = accepted.commit();
    assert(outcome.committed() && lab.has_password("/P/probe"));
    assert(driver->calls > 0 && asked == 1);

    // The revert has no earlier value to write, so an accept does not let it go.
    outcome.accept_irreversible();
    outcome.forbid_irreversible();
    const auto error = expect<bigip::error>([&] { outcome.revert(); }, "bigip.revert.irreversible");
    assert(!error.retryable());
}

// A device with no iApp service and no AS3, and a folder for the service.
class IappDevice : public bigip::Exchange {
  public:
    bigip::RestAnswer send(const bigip::RestMessage &request) override {
        const std::string_view target = request.target;
        const bool absent = target.find("/application/service/") != target.npos || target.find("~appsvcs") != target.npos;
        return {static_cast<std::uint16_t>(absent ? 404 : 200),
                {{"Content-Type", "application/json"}},
                R"({"fullPath":"/P"})"};
    }
};

static void the_inputs_of_an_iapp_give_a_warning() {
    bigip::Drivers drivers;
    const auto connection = bigip::transport::Connection::exchange(std::make_shared<IappDevice>());
    drivers.add("east-a", bigip::Driver::rest(connection));
    const auto adaptor = bigip::Adaptor::open(drivers, bigip::Providers::in_memory());
    const auto device = device_of(adaptor);
    const auto service = device.key("sys/application/service", "/P/shop.app/shop");
    auto tx = device.transaction();
    tx.set(service, {"review"}, R"({"path":"/P/web","generation":5})");
    tx.secret(service, {"parameters"}, bigip::SecretToken{"inputs", std::nullopt, "v1"});
    tx.load();
    const auto preview = tx.preview();
    const auto warnings = preview.warnings();
    assert(preview.blockers().empty() && warnings.size() == 1);
    assert(warnings[0].message().find("a double quote or a backslash") != std::string::npos);
    assert(warnings[0].record().find("/P/shop.app/shop") != std::string::npos);
}

static void a_driver_function_that_throws_gives_no_answer() {
    const auto lab = fixture();
    bigip::Drivers drivers;
    drivers.add("east-a", bigip::Driver::rest(bigip::transport::Connection::exchange(
                              [](const bigip::RestMessage &) -> bigip::RestAnswer {
                                  throw std::runtime_error("the client has no route");
                              })));
    const auto adaptor = bigip::Adaptor::open(drivers);
    const auto device = device_of(adaptor);
    const auto pool = device.key("ltm/pool", POOL);
    try {
        device.load(pool);
        assert(false);
    } catch (const bigip::error &error) {
        assert(error.message().find("no route") == std::string::npos);
        bool nested = false;
        try {
            std::rethrow_if_nested(dynamic_cast<const std::exception &>(error));
        } catch (const std::runtime_error &cause) {
            nested = std::string(cause.what()) == "the client has no route";
        }
        assert(nested);
    }
}

static void a_limit_ends_the_wait_and_not_the_run() {
    const auto lab = fixture();
    bigip::Drivers drivers;
    drivers.add("east-a", bigip::Driver::rest(bigip::transport::Connection::exchange(
                              std::make_shared<ForwardDriver>(lab, 150ms, false))));
    const auto adaptor = bigip::Adaptor::open(drivers);
    const auto device = device_of(adaptor);
    const auto pool = device.key("ltm/pool", POOL);
    auto tx = device.transaction("late");
    set_ratio(tx, pool, WEB1, 6);

    // The limit passes after the admission, while the driver holds the write.
    tx.load();
    const auto error = expect<bigip::timeout_error>([&] { tx.commit(bigip::Call(300ms)); }, "bigip.wait.timeout");
    assert(error.code() == std::errc::timed_out && error.class_name() == "cancelled");
    assert(error.error_code() == bigip::error_class::cancelled);
    try {
        error.raise();
    } catch (const bigip::deadline_error &) {
        assert(false);
    } catch (const bigip::cancelled_error &raised) {
        assert(raised.code() == std::errc::timed_out);
    }

    std::optional<bigip::Run> run;
    for (int i = 0; i < 500 && !(run = tx.run()); ++i) std::this_thread::sleep_for(10ms);
    assert(run);
    assert(error.run_id() && *error.run_id() == run->id());
    const auto outcome = run->outcome();
    assert(outcome.committed() && ratio(lab, WEB1) == 6);
    assert(lab.commits() == 1);
}

static void a_cancel_from_another_thread_ends_the_wait_and_not_the_run() {
    const auto lab = fixture();
    bigip::Drivers drivers;
    drivers.add("east-a", bigip::Driver::rest(bigip::transport::Connection::exchange(
                              std::make_shared<ForwardDriver>(lab, 200ms, false))));
    const auto adaptor = bigip::Adaptor::open(drivers);
    const auto device = device_of(adaptor);
    const auto pool = device.key("ltm/pool", POOL);

    // A call that was cancelled before the wait ends the request: no run, and nothing is sent.
    const bigip::Call done;
    assert(!done.cancelled());
    done.cancel();
    assert(done.cancelled());
    auto early = device.transaction("early");
    set_ratio(early, pool, WEB1, 7);
    const auto refused = expect<bigip::cancelled_error>([&] { early.commit(done); }, "bigip.wait.cancelled");
    assert(refused.code() == std::errc::operation_canceled && !refused.run_id());
    assert(!early.run() && lab.commits() == 0 && lab.writes() == 0);

    // A cancel from another thread ends a wait in progress. The run continues.
    auto tx = device.transaction("cancelled");
    set_ratio(tx, pool, WEB1, 8);
    tx.load();
    std::optional<bigip::cancelled_error> error;
    {
        const bigip::Call call;
        std::thread canceller([&call] {
            std::this_thread::sleep_for(300ms);
            call.cancel();
        });
        try {
            tx.commit(call);
        } catch (const bigip::cancelled_error &caught) {
            error = caught;
        }
        canceller.join();
    }
    assert(error && error->code_text() == "bigip.wait.cancelled" && error->class_name() == "cancelled");
    assert(error->code() == std::errc::operation_canceled);
    assert(!dynamic_cast<const bigip::timeout_error *>(&*error));

    std::optional<bigip::Run> run;
    for (int i = 0; i < 500 && !(run = tx.run()); ++i) std::this_thread::sleep_for(10ms);
    assert(run);
    assert(error->run_id() && *error->run_id() == run->id());
    const auto outcome = run->outcome();
    assert(outcome.committed() && ratio(lab, WEB1) == 8);
    assert(lab.commits() == 1);
}

// A transaction with a change of a policy item and of a pool. The item has an apply cycle, so the
// change makes a switch.
static bigip::Transaction switch_transaction(const bigip::Device &device, const std::string &caption,
                                             std::int64_t value) {
    const auto pool = device.key("ltm/pool", POOL);
    const auto item = device.key("apm/policy/policy-item", "/P/portal_ent");
    auto tx = device.transaction();
    tx.set(item, {"caption"}, caption);
    set_ratio(tx, pool, WEB1, value);
    return tx;
}

static void a_prepared_transaction_switches_on_commit_or_stops() {
    const auto lab = fixture();
    lab.add_portal("/P/portal");
    const auto adaptor = open_fixture(lab);
    const auto device = device_of(adaptor);

    auto tx = switch_transaction(device, "Begin", 7);
    tx.set_hold_limit(120s);
    auto prepared = tx.prepare();
    assert(prepared.preview().ready());
    assert(prepared.run().status().state == "prepared");
    assert(ratio(lab, WEB1) == 2 && lab.locks() == 6);
    assert(prepared.commit().committed());
    assert(ratio(lab, WEB1) == 7 && lab.locks() == 0);
    // Commit uses the handle up.
    const auto done = expect<bigip::conflict_error>([&] { prepared.stop(); }, "bigip.prepare.done");
    assert(done.class_name() == "conflict");

    // A stop gives up the locks and leaves traffic alone.
    auto second = switch_transaction(device, "Again", 3);
    auto held = second.prepare();
    const auto stopped = held.stop();
    assert(stopped.state == "stopped" && stopped.cause);
    assert(ratio(lab, WEB1) == 7 && lab.locks() == 0);
}

static void an_owner_that_traffic_uses_changes_by_copy_or_in_place() {
    const auto lab = fixture();
    lab.add_portal("/P/portal");
    lab.serve("/P/vs", "/P/portal");
    const auto adaptor = open_fixture(lab);
    const auto device = device_of(adaptor);
    const auto item = device.key("apm/policy/policy-item", "/P/portal_ent");
    const auto profile = device.key("apm/profile/access", "/P/portal");

    auto tx = device.transaction();
    tx.set(item, {"caption"}, std::string("Begin"));
    expect<bigip::invalid_error>([&] { tx.activation(profile, "maybe"); }, "bigip.c.argument");
    tx.activation(profile, "in-place");
    tx.load();
    const auto preview = tx.preview();
    assert(preview.ready());
    const auto owners = preview.in_place();
    assert(owners.size() == 1 && owners[0].code_text() == "bigip.activation.in-place");
    assert(owners[0].message().find("before the switch") != std::string::npos);
    assert(tx.commit().committed());
    // In place: the virtual server keeps the profile, with no copy.
    assert(lab.virtual_profiles("/P/vs") == 2);
    assert(!device.present_copy(profile));

    // An edit of an original can follow its copy.
    auto first = device.transaction();
    first.activation(profile, "copy");
    first.set(item, {"caption"}, std::string("First"));
    first.load();
    assert(first.commit().committed());
    const auto copy = device.present_copy(profile);
    assert(copy && copy->key.name().substr(0, 11) == "/P/portal_g" && !copy->version.empty());
    auto second = device.transaction();
    second.follow_copies();
    second.set(item, {"caption"}, std::string("Second"));
    second.load();
    assert(second.preview().ready());

    // A kind without a choice of activation is a blocker.
    auto other = device.transaction();
    other.activation(device.key("ltm/pool", POOL), "copy");
    other.load();
    const auto blocked = other.preview();
    assert(!blocked.ready());
    const auto blockers = blocked.blockers();
    assert(blockers.size() == 1 && blockers[0].code_text() == "bigip.activation.kind");
}

static void an_ordered_list_reads_and_writes_through_its_first_driver() {
    using bigip::transport::Connection;
    const auto lab = fixture();
    const auto rest = std::make_shared<ForwardDriver>(lab, 0ms, false);
    const std::vector<bigip::Driver> ordered{bigip::Driver::tmsh(Connection::fixture(lab)),
                                            bigip::Driver::rest(Connection::exchange(rest))};
    bigip::Drivers drivers;
    drivers.add("east-a", ordered).add("east-b", bigip::Driver::rest(Connection::fixture(lab)));
    const auto adaptor = bigip::Adaptor::open(drivers);
    const auto device = device_of(adaptor);
    const auto pool = device.key("ltm/pool", POOL);

    // The first driver answers, and gives each field that it reads.
    const auto view = device.load(pool);
    const auto observed = view.at(pool);
    assert(observed.source() == "tmsh");
    const auto fields = observed.fields();
    assert(!fields.empty() && observed.source_of(fields[0].name) == "tmsh");
    assert(observed.sources().empty());
    for (const auto &difference : view.differences()) {
        assert(difference.source == "tmsh" && !difference.others.empty());
    }
    for (const auto &[field, others] : observed.differences()) {
        assert(!field.empty() && others.size() == 1 && others[0].source == "rest");
    }
    const auto plain = adaptor.device("east-b").load(pool);
    assert(plain.at(pool).source() == "rest" && plain.differences().empty());

    // tmsh carries the whole change, so it is one switch and has no groups.
    auto tx = device.transaction("ordered-1");
    set_ratio(tx, pool, WEB1, 5);
    tx.load();
    assert(tx.preview().groups().empty());
    tx.accept_ordered();
    const auto outcome = tx.commit();
    assert(outcome.committed() && ratio(lab, WEB1) == 5);
    // REST only read the version and the base MAC, to prove that both reach one device.
    assert(rest->calls == 2);
    outcome.accept_ordered();

    // A list holds only REST and tmsh drivers, and a tmui driver goes to with_tmui().
    bigip::Drivers mixed;
    mixed.add("east-a", {bigip::Driver::rest(Connection::fixture(lab)),
                         bigip::Driver::archive(Connection::bytes("east-a.scf", "x"))});
    expect<bigip::invalid_error>([&] { bigip::Adaptor::open(mixed); }, "bigip.adaptor.drivers");
    using bigip::transport::CaCertificates;
    for (const auto &ca : {CaCertificates::pem("no certificate"), CaCertificates::file("missing.pem")}) {
        expect<bigip::invalid_error>([&] { Connection::https("bigip.example", "admin", ca); }, "bigip.connection.ca");
    }
    expect<bigip::invalid_error>(
        [&] { bigip::Drivers().add("east-a", bigip::Driver::tmui(Connection::fixture(lab))); }, "bigip.c.argument");
}

static void statistics_use_the_retained_view_and_the_configured_tmctl_driver() {
    using bigip::transport::Connection;
    int shell_calls = 0;
    const auto rest = Connection::exchange([&](const bigip::RestMessage &request) -> bigip::RestAnswer {
        if (request.target == "/mgmt/tm/ltm/virtual/~P~service?expandSubcollections=true") {
            assert(request.method == "GET");
            return {200, {}, R"({"fullPath":"/P/service","generation":9})"};
        }
        if (request.target == "/mgmt/tm/auth/user/stat-reader") {
            assert(request.method == "GET");
            return {200, {}, R"({"partitionAccess":[{"name":"all-partitions","role":"admin"}]})"};
        }
        assert(request.method == "POST" && request.target == "/mgmt/tm/util/bash");
        ++shell_calls;
        return {200, {}, R"({"kind":"tm:util:bash:runstate","commandResult":"name,clientside.pkts_in,clientside.pkts_out\n/P/service,9007199254740993,bad\n/P/unseen,1,2\n__bigip_shell_status=0\n"})"};
    }).with_account("stat-reader");
    bigip::Drivers drivers;
    drivers.add("east-a", {bigip::Driver::tmctl(Connection::shell_over_rest(rest)), bigip::Driver::rest(rest)});
    drivers.add("east-b", bigip::Driver::rest(rest));
    const auto adaptor = bigip::Adaptor::open(drivers);
    const auto device = device_of(adaptor);
    const auto view = device.load(device.key("ltm/virtual", "/P/service"));
    const auto other = adaptor.device("east-b");
    expect<bigip::invalid_error>([&] { other.statistics(view, "ltm/virtual"); }, "bigip.key.invalid");
    assert(shell_calls == 0);
    const auto statistics = device.statistics(view, "ltm/virtual");
    assert(shell_calls == 1 && statistics.authority == "east-a");
    const auto &sample = statistics.samples.at(0);
    assert(sample.key.name() == "/P/service" && sample.source == "tmctl" && !sample.time && !sample.epoch);
    bool exact = false;
    for (const auto &[id, value] : sample.values) exact |= value == bigip::Value(std::int64_t{9007199254740993});
    assert(exact);
    assert(statistics.unjoined.at(0).keys.begin()->second == "/P/unseen" && statistics.unjoined[0].matches.empty());
    assert(statistics.refused.at(0).text == "bad" && statistics.refused[0].key.name() == "/P/service");
}

static void persistence_counts_match_the_typed_scope_and_verified_device() {
    using bigip::transport::Connection;
    using namespace bigip::adaptor;
    int reads = 0;
    bool incomplete = false;
    bool changing = false;
    std::string selection;
    const auto rest = Connection::exchange([&](const bigip::RestMessage &request) -> bigip::RestAnswer {
        assert(request.method == "POST" && request.target == "/mgmt/tm/util/bash");
        const auto body = [&]() -> std::string {
            if (request.body.find("show sys version") != std::string_view::npos)
                return R"(Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n)";
            if (request.body.find("list /cm device recursive self-device base-mac") != std::string_view::npos) {
                const auto ending = changing && reads == 5 ? "02" : "01";
                return std::string{R"(cm device /Common/a {\n self-device true\n base-mac 02:00:00:00:00:)"}
                    + ending + R"(\n}\n)";
            }
            assert(request.body.find("show ltm persistence persist-records " + selection) != std::string_view::npos);
            ++reads;
            if (incomplete) return R"(Sys::Persistent Connections\nTotal records returned: 1\n)";
            return reads == 2
                ? R"(Sys::Persistent Connections\nopaque fixture row\nTotal records returned: 1\n)"
                : R"(Sys::Persistent Connections\nTotal records returned: 0\n)";
        }();
        return {200, {{"Content-Type", "application/json"}},
            R"({"kind":"tm:util:bash:runstate","commandResult":")" + body + R"(\n__bigip_shell_status=0\n"})"};
    }, true);
    bigip::Drivers drivers;
    drivers.add("east-a", bigip::Driver::tmsh(Connection::shell_over_rest(rest)));
    const auto adaptor = bigip::Adaptor::open(drivers);
    const auto device = device_of(adaptor);
    const auto ipv4 = bigip::parse_address("192.0.2.10%0");
    const auto ipv6 = bigip::parse_address("2001:db8::1%12");
    const auto start = std::chrono::system_clock::now();
    selection = "client-addr 192.0.2.10%0";
    const auto first = device.persistence_count(PersistenceClient{ipv4});
    assert(first.records == 0 && std::get<PersistenceClient>(first.query).address == ipv4);
    assert(first.device.member == "baseMac:02:00:00:00:00:01" && first.device.version == "21.1.0.4"
           && first.device.build == "0.0.3");
    assert(first.read_started_at >= start && first.read_started_at <= std::chrono::system_clock::now());

    selection = "node-addr 2001:db8::1%12";
    const auto second = device.persistence_count(PersistenceNode{ipv6});
    assert(second.records == 1 && std::get<PersistenceNode>(second.query).address == ipv6);
    selection = "pool /Tenant/App/web node-addr 2001:db8::1%12 node-port 8443";
    const auto third = device.persistence_count(PersistencePoolMember{"/Tenant/App/web", ipv6, 8443});
    const auto &member = std::get<PersistencePoolMember>(third.query);
    assert(third.records == 0 && member.address == ipv6 && member.pool == "/Tenant/App/web" && member.port == 8443);

    selection = "client-addr 192.0.2.10%0";
    incomplete = true;
    expect<bigip::integrity_error>(
        [&] { device.persistence_count(PersistenceClient{ipv4}); }, "bigip.persistence.reply");
    incomplete = false;
    changing = true;
    expect<bigip::integrity_error>(
        [&] { device.persistence_count(PersistenceClient{ipv4}); }, "bigip.device.identity-changed");
    expect<bigip::invalid_error>(
        [&] { device.persistence_count(PersistencePoolMember{"/Tenant/App/web", ipv6, 0}); }, "bigip.c.argument");
    const auto call = bigip::Call();
    call.cancel();
    expect<bigip::cancelled_error>(
        [&] { device.persistence_count(PersistenceClient{ipv4}, call); }, "bigip.wait.cancelled");
    assert(reads == 5);
}

static std::vector<bigip::Claim> adopt(const bigip::Device &device, const bigip::Key &pool, std::string_view owner,
                                       const bigip::View *expected = nullptr) {
    bigip::Adoption adoption;
    adoption.owner = owner;
    adoption.managed = {"members"};
    adoption.actor = "ops";
    adoption.approval = "CHG-1";
    adoption.expected = expected;
    return device.adopt({pool}, adoption);
}

static void an_adoption_is_a_claim_that_blocks_another_owner() {
    const auto lab = fixture();
    const auto adaptor = open_fixture(lab);
    const auto device = device_of(adaptor);
    const auto pool = device.key("ltm/pool", POOL);

    const auto review = device.load(pool);
    const auto claims = adopt(device, pool, "shop", &review);
    assert(claims.size() == 1);
    const auto &claim = claims[0];
    assert(claim.authority() == "east-a" && claim.key() == pool && claim.owner() == "shop");
    assert(claim.managed() == std::vector<std::string_view>{"members"});
    assert(claim.actor() == "ops" && claim.approval() == "CHG-1");
    assert(claim.revision() && !claim.digest().empty() && claim.at() > 0);
    const auto found = device.claims({pool});
    assert(found.size() == 1 && found[0] && *found[0] == claim);
    assert(lab.writes() == 0);

    // A claim of another owner blocks a transaction without an owner, and one of another owner.
    const std::vector<std::optional<std::string_view>> others = {std::nullopt, "billing"};
    for (const auto &owner : others) {
        auto tx = device.transaction(std::nullopt, owner);
        set_ratio(tx, pool, WEB1, 5);
        tx.load();
        const auto blockers = tx.preview().blockers();
        assert(blockers.size() == 1 && blockers[0].code_text() == "bigip.ownership.other");
        expect<bigip::conflict_error>([&] { tx.commit(); }, "bigip.ownership.other");
    }
    expect<bigip::conflict_error>([&] { adopt(device, pool, "billing"); }, "bigip.ownership.other");
    assert(lab.writes() == 0);

    auto tx = device.transaction();
    tx.set_owner("shop");
    set_ratio(tx, pool, WEB1, 5);
    assert(tx.commit().committed() && ratio(lab, WEB1) == 5);

    const auto gone = device.relinquish({pool}, "shop", "ops", "CHG-2");
    assert(gone.size() == 1 && gone[0].owner() == "shop");
    const auto none = device.claims({pool});
    assert(none.size() == 1 && !none[0]);
    expect<bigip::not_found_error>([&] { device.relinquish({pool}, "shop", "ops", "CHG-2"); },
                                   "bigip.ownership.none");

    // An adoption needs the object as the review read it.
    expect<bigip::stale_error>([&] { adopt(device, pool, "shop", &review); }, "bigip.adopt.changed");
    bigip::Adoption empty;
    empty.owner = "shop";
    empty.actor = "ops";
    expect<bigip::invalid_error>([&] { device.adopt({pool}, empty); }, "bigip.adopt.invalid");
    const auto absent = device.key("ltm/pool", "/P/none");
    expect<bigip::not_found_error>([&] { adopt(device, absent, "shop"); }, "bigip.adopt.absent");
}

static void an_archive_resolves_its_passphrase_only_for_an_encrypted_read() {
    const char *configured = std::getenv("BIGIP_ARCHIVE_FIXTURES");
    const std::filesystem::path fixtures = configured ? configured : "../bigip-archive-rs/fixtures";
    if (!std::filesystem::is_directory(fixtures)) {
        std::cout << "archive passphrase: skipped, the pinned archive fixture directory is absent\n";
        return;
    }
    const auto read = [&](const char *name) {
        std::ifstream file(fixtures / name, std::ios::binary);
        return std::string(std::istreambuf_iterator<char>(file), {});
    };
    int asked = 0;
    bool deny = false;
    auto providers = bigip::Providers::in_memory();
    providers.secrets([&](const bigip::SecretLookup &lookup) -> std::optional<bigip::SecretValue> {
        ++asked;
        assert(lookup.location == "archive-passphrase" && lookup.version == "v1");
        if (deny) throw std::runtime_error("private resolver message");
        return read("sample.passphrase");
    });
    using bigip::transport::Connection;
    const bigip::SecretToken token{"archive-passphrase", std::nullopt, "v1"};
    const auto plain = Connection::file((fixtures / "sample.ucs").string());
    const auto encrypted = Connection::file((fixtures / "sample-encrypted.ucs").string());
    const auto content = read("sample-encrypted.ucs");
    bigip::Drivers drivers;
    drivers.add("plain", bigip::Driver::archive(plain, {"ucs", token}));
    drivers.add("file", bigip::Driver::archive(encrypted, {"ucs", token}));
    drivers.add("bytes", bigip::Driver::archive(Connection::bytes("snapshot", content), {std::nullopt, token}));
    drivers.add("later", bigip::Driver::archive(encrypted, {"ucs", token}));
    drivers.add("wrong", bigip::Driver::archive(encrypted, {"qkview", token}));
    const auto adaptor = bigip::Adaptor::open(drivers, providers);
    const auto load = [&](const char *authority) {
        const auto device = adaptor.device(authority);
        const auto pool = device.key("ltm/pool", "/Common/web_pool");
        const auto view = device.load({pool});
        assert(view.at(pool).presence() == bigip::Presence::present);
    };
    load("plain");
    expect<bigip::error>([&] { load("wrong"); }, "bigip.archive.format");
    assert(asked == 0);
    for (const auto *authority : {"file", "bytes", "file"}) load(authority);
    assert(asked == 2);
    deny = true;
    const auto refused = expect<bigip::error>([&] { load("later"); }, "bigip.archive.decrypt");
    assert(refused.message().find("private resolver message") == std::string::npos);
    expect<bigip::invalid_error>([&] { (void)bigip::Driver::archive(plain, {"zip"}); }, "bigip.archive.format");
}

static void an_exchange_can_load_from_the_device_that_calls_it() {
    const auto lab = fixture();
    const auto alive = std::make_shared<int>(0);
    const bigip::Device *caller = nullptr;
    std::size_t nested = 0;
    {
        bigip::Drivers drivers;
        drivers.add("east-a", bigip::Driver::rest(bigip::transport::Connection::exchange(
                                  [&, alive](const bigip::RestMessage &request) {
                                      if (const auto *device = std::exchange(caller, nullptr)) {
                                          nested = device->load(device->key("ltm/pool", POOL)).size();
                                      }
                                      return lab.answer(request);
                                  })));
        const auto adaptor = bigip::Adaptor::open(drivers);
        const auto device = device_of(adaptor);
        caller = &device;
        assert(device.load(device.key("ltm/pool", POOL)).size() == 1 && nested == 1);
        assert(alive.use_count() > 1);
    }
    // The function is gone with the last object that can call it.
    assert(alive.use_count() == 1);
}

static void workload_constructors_return_unadmitted_drafts() {
    const auto lab = fixture();
    const auto adaptor = open_fixture(lab);
    const auto device = device_of(adaptor);
    const bigip::SecretToken inputs{"inputs", std::nullopt, "v1"};
    const auto classic = device.iapp_creation("/P/shop", "/P/web", 5, inputs, "payments", "classic");
    assert(classic.request_id() == "classic" && !classic.run());
    const auto lx = device.iapps_lx_creation("shop", "91f50c46-cbc2-45cc-a086-e9ef9383eb3e", 6,
                                            inputs, "payments", "lx");
    assert(lx.request_id() == "lx" && !lx.run());
    const auto native = device.workload(
        R"({"version":1,"application":"shop","owner":"payments","components":{"web":{"kind":"ltm/pool","role":"east","name":"/P/web"}}})",
        R"({"east":"east-a"})", "native");
    assert(native.request_id() == "native" && !native.run());
    assert(lab.writes() == 0);
}

static void onboarding_refuses_invalid_or_unavailable_inputs_without_writes() {
    const auto lab = fixture();
    const auto adaptor = open_fixture(lab);
    const auto device = device_of(adaptor);
    expect<bigip::error>([&] { (void)device.onboarding_extension(); }, "bigip.rest.400");
    const auto error = expect<bigip::error>(
        [&] { (void)device.onboarding_preview(R"({"password": fixture-secret})"); },
        "bigip.c.argument");
    assert(error.message().find("fixture-secret") == std::string::npos);
    expect<bigip::invalid_error>([&] { (void)device.onboarding_task("../info"); }, "bigip.key.invalid");
    assert(lab.writes() == 0);
}

static void onboarding_results_own_their_values() {
    const std::string id = "d7b29a78-374f-4d15-ae25-90e23bfc312c";
    const std::string root = "/mgmt/shared/declarative-onboarding";
    unsigned reads = 0;
    const auto connection = bigip::transport::Connection::exchange(
        [&](const bigip::RestMessage &request) -> bigip::RestAnswer {
            assert(request.method == "GET" && request.body.empty());
            ++reads;
            if (request.target == root + "/info") {
                return {200, {}, R"({"version":"1.49.0","schemaCurrent":"1.47.0","schemaMinimum":"1.0.0"})"};
            }
            assert(request.target == root + "/task/" + id);
            if (reads == 4) return {200, {}, "{\"id\":\"" + id + "\"}"};
            return {200, {}, "{\"id\":\"" + id + "\",\"result\":{\"status\":\"OK\",\"code\":200}}"};
        });
    const auto [extension, completed, unknown] = [&] {
        bigip::Drivers drivers;
        drivers.add("east-a", bigip::Driver::rest(connection));
        const auto adaptor = bigip::Adaptor::open(drivers);
        const auto device = device_of(adaptor);
        auto installed = device.onboarding_extension();
        assert(device.onboarding_extension_json().find("\"schema_current\":\"1.47.0\"") != std::string::npos);
        auto done = device.onboarding_task(id);
        auto absent = device.onboarding_task(id);
        assert(device.onboarding_task_json(id).find("\"state\":\"succeeded\"") != std::string::npos);
        assert(reads == 5);
        return std::tuple{std::move(installed), std::move(done), std::move(absent)};
    }();
    assert(extension.version == "1.49.0" && extension.schema_current == "1.47.0");
    assert(extension.schema_minimum == "1.0.0");
    assert(completed.id == id && completed.state == bigip::OnboardingTaskState::succeeded);
    assert(completed.result_code == 200 && !completed.rolled_back && !completed.message_id);
    assert(unknown.id == id && unknown.state == bigip::OnboardingTaskState::unknown);
    assert(!unknown.result_code && !unknown.rolled_back && !unknown.message_id);
}

static void an_estate_stage_prepares_stops_and_commits() {
    const auto east = fixture();
    const auto west = fixture();
    bigip::Drivers drivers;
    drivers.add("east-a", bigip::Driver::rest(bigip::transport::Connection::fixture(east)));
    drivers.add("west-a", bigip::Driver::rest(bigip::transport::Connection::fixture(west)));
    const auto adaptor = bigip::Adaptor::open(drivers);
    const auto estate = bigip::Estate::open(adaptor);
    expect<bigip::invalid_error>(
        [&] { (void)estate.transaction("checkout", "duplicate", {"east-a", "east-a"}); },
        "bigip.c.argument");

    for (const bool stop : {true, false}) {
        auto stage = estate.transaction("checkout", stop ? "stop" : "apply", {"east-a", "west-a"},
                                        bigip::EstateFailurePolicy::hold);
        const auto id = stage.id();
        for (const auto authority : {"east-a", "west-a"}) {
            const auto device = adaptor.device(authority);
            auto draft = device.transaction();
            set_ratio(draft, device.key("ltm/pool", POOL), WEB1, 6);
            stage.use_draft(draft);
        }
        const auto preview = stage.preview();
        assert(preview.guarantee == "mixed-versions" && (preview.names == std::vector<std::string>{"east-a", "west-a"}));
        assert(preview.participants.size() == 2 && preview.participants[1].name == "west-a");
        assert(preview.participants[1].preview.ready() && preview.participants[1].preview.changes().size() == 1);
        assert(!preview.approval && preview.config_sync.empty() && stage.cohorts().empty());
        auto prepared = stage.prepare();
        assert(prepared.id() == id);
        const auto status = estate.status(id);
        assert(status.id == id && status.state == "prepared" && !status.decided && !status.closed);
        assert(ratio(east, WEB1) == 2 && ratio(west, WEB1) == 2);
        if (stop) {
            assert(prepared.stop().state == "aborted");
            assert(ratio(east, WEB1) == 2 && ratio(west, WEB1) == 2);
        } else {
            const auto outcomes = prepared.commit();
            assert(outcomes.size() == 2 && outcomes[0].name == "east-a" && outcomes[1].name == "west-a");
            assert(outcomes[0].committed && !outcomes[0].run.empty());
            assert(ratio(east, WEB1) == 6 && ratio(west, WEB1) == 6);
        }
    }
    assert(estate.recover().empty());
}

static void log_profile_classification_carries_marker_evidence() {
    const auto connection = bigip::transport::Connection::exchange([](const bigip::RestMessage &request) -> bigip::RestAnswer {
        assert(request.method == "GET" && request.target.find("/mgmt/tm/security/log/profile") == 0);
        return {200, {}, R"({"items":[
            {"name":"system","partition":"Common","fullPath":"/Common/system","builtIn":"enabled","generation":12},
            {"name":"unread","partition":"Common","fullPath":"/Common/unread"}
        ]})"};
    });
    bigip::Drivers drivers;
    drivers.add("east-a", bigip::Driver::rest(connection));
    const auto device = device_of(bigip::Adaptor::open(drivers));
    bigip::LoadOptions options;
    options.kinds = {"security/log/profile"};
    options.whole = true;
    const auto view = device.load(options);
    const auto system = view.at(device.key("security/log/profile", "/Common/system")).classification();
    assert(system.kind == bigip::ClassificationKind::system && system.field == "built-in");
    assert(system.source == "rest" && system.revision == 12);
    const auto unread = view.at(device.key("security/log/profile", "/Common/unread")).classification();
    assert(unread.kind == bigip::ClassificationKind::unknown && unread.field.empty());
    assert(unread.source.empty() && !unread.revision);
}

static void certificate_expiry_owns_typed_evidence() {
    unsigned reads = 0;
    const auto inventory = [&] {
        const auto connection = bigip::transport::Connection::exchange([&](const bigip::RestMessage &request) -> bigip::RestAnswer {
            assert(request.method == "GET" && request.body.empty());
            assert(request.target.find("/mgmt/tm/sys/file/ssl-cert") == 0);
            ++reads;
            return {200, {}, R"({"items":[
                {"name":"expiry.crt","partition":"Common","fullPath":"/Common/expiry.crt","expirationDate":2147483648},
                {"name":"missing.crt","partition":"Common","fullPath":"/Common/missing.crt"}
            ]})"};
        });
        bigip::Drivers drivers;
        drivers.add("east-a", bigip::Driver::rest(connection));
        const auto device = device_of(bigip::Adaptor::open(drivers));
        bigip::LoadOptions options;
        options.kinds = {"sys/file/ssl-cert"};
        options.whole = true;
        const auto view = device.load(options);
        const auto before = reads;
        auto found = bigip::tls::certificate_expiry_inventory(view);
        assert(reads == before && reads != 0);
        return found;
    }();
    assert(inventory.authority == "east-a" && inventory.complete && !inventory.refusal);
    assert(inventory.files.size() == 2);
    assert(inventory.read_at && inventory.read_at->seconds > 0);
    assert(inventory.files[0].key.name() == "/Common/expiry.crt");
    const auto expiry = std::get<bigip::tls::Timestamp>(inventory.files[0].expires);
    assert(expiry.seconds == INT64_C(2147483648) && expiry.nanoseconds == 0);
    const auto &unavailable = std::get<bigip::tls::ExpiryUnavailable>(inventory.files[1].expires);
    assert(inventory.files[1].key.name() == "/Common/missing.crt");
    assert(unavailable.state == bigip::tls::ExpiryState::missing && !unavailable.unread_reason);

    const auto connection = bigip::transport::Connection::bytes("saved.scf",
        "sys file ssl-cert /Common/saved.crt {\n    revision 1\n}\n");
    bigip::Drivers drivers;
    drivers.add("east-a", bigip::Driver::archive(connection));
    const auto device = device_of(bigip::Adaptor::open(drivers));
    bigip::LoadOptions options;
    options.kinds = {"sys/file/ssl-cert"};
    const auto saved = bigip::tls::certificate_expiry_inventory(device.load(options));
    assert(saved.files.size() == 1 && saved.files[0].key.name() == "/Common/saved.crt");
    const auto &unread = std::get<bigip::tls::ExpiryUnavailable>(saved.files[0].expires);
    assert(unread.state == bigip::tls::ExpiryState::unread && unread.unread_reason);
}

static void encrypted_ucs_streams_into_cpp_staging() {
    UcsStreamFixture fixture{};
    const auto connection = bigip::transport::Connection::exchange([&](const bigip::RestMessage &request) {
        assert(request.method == "GET");
        const auto header = std::find_if(request.headers.begin(), request.headers.end(),
            [](const auto &field) { return field.first == "content-range"; });
        const auto range = header == request.headers.end() ? std::string{} : std::string(header->second);
        const std::string path(request.target);
        UcsStreamReply reply{};
        ucs_fixture_read(&fixture, path.c_str(), range.empty() ? nullptr : range.c_str(), &reply);
        bigip::RestAnswer answer{200, {}, std::string(reply.body, reply.size)};
        if (reply.range) answer.headers.emplace_back("Content-Range", reply.range);
        return answer;
    }, true).with_account("ucs-reader");
    bigip::Drivers drivers;
    drivers.add("east-a", bigip::Driver::rest(connection));
    const auto adaptor = bigip::Adaptor::open(drivers);
    const auto device = device_of(adaptor);
    const bigip::adaptor::EncryptedUcsRequest request{
        {UCS_TEST_MEMBER, UCS_TEST_VERSION, UCS_TEST_BUILD}, "reviewed.ucs", UCS_TEST_SHA256, UCS_TEST_SIZE,
    };

    std::ostringstream staged;
    const bigip::adaptor::EncryptedUcsReceipt receipt = device.download_encrypted_ucs(request, UCS_TEST_SIZE, staged);
    assert(fixture.downloads == 2 && staged.str() == UCS_TEST_BODY);
    assert(receipt.size == UCS_TEST_SIZE && receipt.sha256 == UCS_TEST_SHA256);
    assert(receipt.device.member == UCS_TEST_MEMBER && receipt.device.build == UCS_TEST_BUILD);

    fixture.downloads = 0;
    std::ostream refuse(nullptr);
    expect<bigip::unavailable_error>([&] { (void)device.download_encrypted_ucs(request, UCS_TEST_SIZE, refuse); },
                                     "bigip.file.sink");
    assert(fixture.downloads == 1);
}

int main() {
    encrypted_ucs_streams_into_cpp_staging();
    workload_constructors_return_unadmitted_drafts();
    as3_drafting_and_comparison_are_separate();
    onboarding_refuses_invalid_or_unavailable_inputs_without_writes();
    onboarding_results_own_their_values();
    certificate_expiry_owns_typed_evidence();
    log_profile_classification_carries_marker_evidence();
    an_estate_stage_prepares_stops_and_commits();
    a_composition_owns_its_drivers();
    a_load_gives_a_typed_view();
    a_transaction_commits_and_reverts();
    a_named_entry_is_added_or_deleted();
    edits_converge_pending_and_a_stored_preview();
    a_driver_of_the_program_carries_a_secret();
    the_inputs_of_an_iapp_give_a_warning();
    a_driver_function_that_throws_gives_no_answer();
    an_archive_resolves_its_passphrase_only_for_an_encrypted_read();
    a_limit_ends_the_wait_and_not_the_run();
    a_cancel_from_another_thread_ends_the_wait_and_not_the_run();
    a_prepared_transaction_switches_on_commit_or_stops();
    an_owner_that_traffic_uses_changes_by_copy_or_in_place();
    an_ordered_list_reads_and_writes_through_its_first_driver();
    statistics_use_the_retained_view_and_the_configured_tmctl_driver();
    persistence_counts_match_the_typed_scope_and_verified_device();
    an_adoption_is_a_claim_that_blocks_another_owner();
    an_exchange_can_load_from_the_device_that_calls_it();
    std::cout << "adaptor: ok\n";
    return 0;
}
