// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Caches and lists of drivers in C++: what a kept answer can serve, and what always reads the device.

#include "cpp/bigip.hpp"
#include "cpp/bigip/model/ltm.hpp"

#undef NDEBUG
#include <cassert>
#include <chrono>
#include <iostream>
#include <map>
#include <string>
#include <type_traits>
#include <vector>

using namespace std::chrono_literals;
using bigip::Driver;
using bigip::transport::Connection;
namespace ltm = bigip::model::ltm;

static const std::string POOL = "/P/checkout";
static const std::string WEB1 = "/P/web1:8443";

static_assert(std::is_same_v<decltype(std::declval<bigip::Device>().names<ltm::Pool>()),
                             std::vector<bigip::model::Ref<ltm::Pool>>>);

struct Lab {
    bigip::FixtureDevice device = bigip::FixtureDevice::pool(POOL, {{WEB1, 2}});
    int requests = 0;
    bool drop_switch = false; // The device does the next switch, and its reply is lost.

    Driver rest() {
        return Driver::rest(Connection::exchange([this](const bigip::RestMessage &request) {
            ++requests;
            auto answer = device.answer(request);
            if (drop_switch && request.method == "PATCH" && request.target.find("/mgmt/tm/transaction/") == 0) {
                drop_switch = false;
                throw std::runtime_error("the reply is lost");
            }
            return answer;
        }));
    }
    Driver tmsh() const { return Driver::tmsh(Connection::fixture(device)); }
    // A change by another program, which the caches of this one do not see.
    void change_elsewhere(std::int64_t value) const;
};

struct Site {
    explicit Site(const Driver &driver)
        : adaptor(bigip::Adaptor::open(bigip::Drivers().add("east-a", driver))), device(adaptor.device("east-a")) {}

    static bigip::LoadOptions pools() {
        bigip::LoadOptions options;
        options.kinds = {ltm::Pool::kind};
        return options;
    }
    bigip::View load(std::chrono::milliseconds max_age = 1h) const { return device.load_kept(pools(), max_age); }
    std::int64_t ratio(std::chrono::milliseconds max_age = 1h) const { return ratio_in(load(max_age)); }
    static std::int64_t ratio_in(const bigip::View &view) {
        return view.at<ltm::Pool>(POOL).members().at(WEB1).ratio().value();
    }
    bigip::Transaction change(std::int64_t value) const {
        auto tx = device.transaction();
        tx.set(device.key("ltm/pool", POOL), {"members", WEB1, "ratio"}, value);
        return tx;
    }

    bigip::Adaptor adaptor;
    bigip::Device device;
};

void Lab::change_elsewhere(std::int64_t value) const { assert(Site(tmsh()).change(value).commit().committed()); }

template <typename Error, typename Call>
static void expect(Call call, const std::string &code) {
    try {
        call();
    } catch (const Error &error) {
        if (error.code_text() == code) return;
        std::cerr << "expected " << code << ", got " << error.code_text() << ": " << error.message() << '\n';
        assert(false);
    }
    std::cerr << "expected " << code << ", got no error\n";
    assert(false);
}

static void a_kept_answer_serves_a_load() {
    Lab lab;
    const Site site(lab.rest().cached(1h, 1 << 20));
    const auto start = std::chrono::system_clock::now();
    const auto first = site.load();
    const auto answered = std::chrono::system_clock::now();
    const auto requests = lab.requests;
    lab.change_elsewhere(5);

    const auto second = site.load();
    assert(lab.requests == requests && Site::ratio_in(second) == 2);
    assert(second.read_at() && *second.read_at() >= start - 1ms && *second.read_at() <= answered);
    const auto caches = site.device.caches();
    assert(caches.size() == 1 && caches[0].entries > 0 && caches[0].bytes > 0);
    assert(caches[0].hits > 0 && caches[0].misses > 0 && caches[0].writes == 0);

    // With no age the device answers, and the cache keeps the new answer.
    assert(site.ratio(0ms) == 5 && site.ratio() == 5);
    lab.change_elsewhere(6);
    assert(site.ratio(1h) == 5);
    site.device.clear_caches();
    assert(site.device.caches()[0].entries == 0 && site.ratio() == 6);
    expect<bigip::invalid_error>([&] { site.load(-1ms); }, "bigip.c.argument");
}

static void a_load_without_an_age_is_fresh() {
    Lab lab;
    const Site site(lab.rest().cached(1h, 1 << 20));
    const auto estate = bigip::Estate::open(site.adaptor);
    const auto ratio = [](const std::map<std::string, bigip::EstateView> &views) {
        assert(views.size() == 1 && !views.at("east-a").failure);
        return Site::ratio_in(*views.at("east-a").view);
    };
    assert(ratio(estate.load_kept(Site::pools(), 1h)) == 2);
    lab.change_elsewhere(5);
    assert(ratio(estate.load_kept(Site::pools(), 1h)) == 2);
    assert(ratio(estate.load(Site::pools())) == 5);
    lab.change_elsewhere(6);
    assert(site.ratio() == 5 && Site::ratio_in(site.device.load<ltm::Pool>()) == 6);
    expect<bigip::invalid_error>([&] { estate.load_kept(Site::pools(), -1ms); }, "bigip.c.argument");
}

static void names_come_from_the_cache() {
    Lab lab;
    const Site site(lab.rest().cached(1h, 1 << 20));
    const auto names = site.device.names_kept<ltm::Pool>(1h);
    assert(names.size() == 1 && names[0].name() == POOL);
    const auto requests = lab.requests;
    const auto keys = site.device.names_kept("ltm/pool", 1h);
    assert(keys.size() == 1 && keys[0].kind() == "ltm/pool" && keys[0].name() == POOL);
    assert(requests > 0 && lab.requests == requests);
    assert(site.device.names<ltm::Pool>().size() == 1 && lab.requests > requests);
}

static void a_write_never_uses_a_kept_answer() {
    Lab lab;
    const Site site(lab.rest().cached(1h, 1 << 20));
    const auto kept = site.load();
    lab.change_elsewhere(5);
    assert(site.ratio() == 2);

    // The value before the change is that of the device, and not the kept one.
    auto tx = site.change(7);
    tx.load();
    assert(tx.preview().changes().at(0).before == bigip::Value(5));

    // An adoption finds that the device changed after the kept view.
    bigip::Adoption adoption;
    adoption.owner = "shop";
    adoption.actor = "ops";
    adoption.approval = "CHG-1";
    adoption.expected = &kept;
    const auto pool = site.device.key("ltm/pool", POOL);
    expect<bigip::stale_error>([&] { site.device.adopt({pool}, adoption); }, "bigip.adopt.changed");

    // The write empties the cache.
    const auto outcome = site.change(7).commit();
    assert(outcome.committed() && site.ratio() == 7);

    // A revert finds a later change by another program, although the cache does not have it.
    lab.change_elsewhere(9);
    assert(site.ratio() == 7);
    try {
        outcome.revert();
        assert(false);
    } catch (const bigip::error &) {
    }
    assert(site.ratio(0ms) == 9);
}

static void a_recovery_reads_from_the_device() {
    Lab lab;
    const Site site(lab.rest().cached(1h, 1 << 20));
    assert(site.ratio() == 2);
    lab.drop_switch = true;
    try {
        site.change(4).commit();
        assert(false);
    } catch (const bigip::error &) {
    }
    const auto runs = site.adaptor.recover();
    assert(runs.size() == 1 && runs[0].state == "committed");
    assert(site.device.caches()[0].writes == 0 && site.ratio() == 4);
}

static void caches_and_lists_nest() {
    Lab lab;
    const std::vector<std::pair<Driver, std::size_t>> trees{
        {Driver::ordered({lab.rest(), lab.tmsh()}).cached(1h, 1 << 20), 1},
        {Driver::ordered({lab.rest().cached(1h, 1 << 20), lab.tmsh()}), 1},
        {Driver::ordered({Driver::ordered({lab.rest(), lab.tmsh()}).cached(1h, 1 << 20)}).cached(1min, 1024 * 1024), 2},
    };
    std::int64_t value = 10;
    for (const auto &[tree, caches] : trees) {
        const Site site(tree);
        assert(site.device.caches().size() == caches);
        site.load();
        assert(site.change(++value).commit().committed() && site.ratio() == value);
    }
}

static void a_name_belongs_to_a_real_driver() {
    Lab lab;
    const Site site(lab.rest().with_name("main").cached(1h, 1 << 20));
    assert(site.load().at<ltm::Pool>(POOL).observation().source() == "main");
    expect<bigip::invalid_error>([&] { lab.rest().cached(1h, 1 << 20).with_name("main"); }, "bigip.c.argument");
    expect<bigip::invalid_error>([&] { Site(Driver::ordered({lab.rest(), lab.rest()})); }, "bigip.adaptor.drivers");
}

int main() {
    a_kept_answer_serves_a_load();
    a_load_without_an_age_is_fresh();
    names_come_from_the_cache();
    a_write_never_uses_a_kept_answer();
    a_recovery_reads_from_the_device();
    caches_and_lists_nest();
    a_name_belongs_to_a_real_driver();
    std::cout << "cache: ok\n";
}
