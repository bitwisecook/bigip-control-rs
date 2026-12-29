// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#undef NDEBUG
#include <cassert>
#include <functional>
#include <type_traits>

static const std::string secret = "sentinel-hunter2";

// An in-process device for inspecting responses and callback failures.
class Device : public bigip::Exchange {
public:
    std::function<void()> before_answer = [] {};
    std::uint16_t status = 200;
    bool verifies = true; // the device is in this process

    bool verifies_tls() const override { return verifies; }

    bigip::RestAnswer send(const bigip::RestMessage &request) override {
        before_answer();
        for (const auto &header : request.headers) assert(header.first != "authorization");
        if (request.target == "/mgmt/tm/sys/version") {
            return answer(R"({"entries":{"version":{"nestedStats":{"entries":{
                "Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}})");
        }
        if (request.target == "/mgmt/tm/cm/device") {
            return answer(R"({"items":[{"selfDevice":true,"machineId":"lab"}]})");
        }
        if (request.target == "/mgmt/tm/ltm/monitor/http?"
            "%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition"
            "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0") {
            return answer(R"({"kind":"tm:ltm:monitor:http:httpcollectionstate","totalItems":2,)"
                          R"("items":[{"name":"probe","partition":"Common","fullPath":"/Common/probe",)"
                          R"("generation":12,"interval":5},)"
                          R"({"name":"second","partition":"Common","fullPath":"/Common/second",)"
                          R"("generation":24,"interval":7}]})");
        }
        throw std::invalid_argument("Unexpected request");
    }

private:
    bigip::RestAnswer answer(std::string body) const {
        return {status, {{"Content-Type", "application/json"}, {"Set-Cookie", "a=1"}, {"Set-Cookie", "b=\xe9"}}, std::move(body)};
    }
};

// Returns the text of the exception that the driver threw. The error of the library does not have it.
template <typename Cause, typename Error = std::runtime_error, typename Call>
static std::string cause(Call call) {
    try {
        call();
    } catch (const Error &error) {
        assert(std::string(error.what()).find(secret) == std::string::npos);
        try {
            std::rethrow_if_nested(error);
        } catch (const Cause &cause) {
            return cause.what();
        }
    }
    return {};
}

static std::string cookies(const bigip::Driver &driver) {
    std::string text;
    for (const auto &[name, value] : driver.inspect(bigip::RestMethod::get, "/mgmt/tm/sys/version", {}).headers()) {
        if (name == "set-cookie") text += value + ';';
    }
    return text;
}

int main() {
    using bigip::transport::Connection;
    static_assert(std::is_abstract_v<bigip::Exchange>);
    const auto device = std::make_shared<Device>();
    {
        const auto driver = bigip::Driver::rest(Connection::exchange(device));
        assert(device.use_count() == 2 && cookies(driver) == "a=1;b=\xe9;");
        const auto read = [&] { cookies(driver); };
        device->before_answer = [] { throw std::out_of_range(secret); };
        assert(cause<std::out_of_range>(read) == secret);
        device->before_answer = [] {};
        device->status = 99;
        assert(cause<std::invalid_argument>(read) == "The answer of the driver has an invalid status or header");
        // The last exception does not stay for the next error.
        device->status = 200;
        bool refused = false;
        try {
            driver.inspect(bigip::RestMethod::get, "not a route", {});
        } catch (const bigip::invalid_error &error) {
            refused = dynamic_cast<const std::nested_exception *>(&error) == nullptr;
        }
        assert(refused);

        // A cancelled call sends nothing.
        int sent = 0;
        device->before_answer = [&sent] { ++sent; };
        const bigip::Call call;
        call.cancel();
        refused = false;
        try {
            driver.inspect(bigip::RestMethod::get, "/mgmt/tm/sys/version", {}, {}, {nullptr, &call});
        } catch (const bigip::cancelled_error &error) {
            refused = error.code_text() == "bigip.wait.cancelled";
        }
        assert(refused && sent == 0);
        device->before_answer = [] {};
    }
    const auto inventory = [&] {
        const auto driver = bigip::Driver::rest(Connection::exchange(device));
        return driver.inventory({"site", "ltm/monitor/http", "Common", {"interval"}, 2, 2});
    }();
    assert(inventory.authority() == "site" && inventory.member() == "machineId:lab");
    assert(inventory.version() == "21.1.0.1" && inventory.build() == "0.0.26");
    assert(inventory.size() == 2 && inventory.read_at_ms() > 0);
    const auto row = inventory.at(0);
    assert(row.key().name() == "/Common/probe" && row.revision() == 12);
    assert(row.fields().size() == 1 && row.differences().empty());
    assert(std::get<std::int64_t>(row.at("interval").value.variant()) == 5);
    bool outside = false;
    try {
        inventory.at(2);
    } catch (const std::out_of_range &) {
        outside = true;
    }
    assert(outside);
    const auto retained_view = [&] {
        const auto snapshot = bigip::InventorySnapshot::from({std::cref(inventory)});
        const auto linked = snapshot.link(row.key(), "send");
        assert(linked.state == bigip::InventorySnapshot::LinkState::not_loaded && !linked.target);
        return snapshot.view();
    }();
    assert(retained_view.authority() == "site" && retained_view.size() == 2);
    assert(retained_view.at(row.key()).revision() == 12);
    auto scans = [&] {
        const auto snapshot = bigip::InventorySnapshot::from({std::cref(inventory)});
        return std::make_pair(
            snapshot.scan({"ltm/monitor/http", "Common"}),
            snapshot.scan({"ltm/monitor/http", "Common", std::vector<std::string_view>{}}));
    }();
    assert(scans.first.shares_revision(scans.second) && !scans.first.has_coverage());
    const auto cursor = [&] {
        const auto first_page = scans.first.page(1);
        assert(first_page.size() == 1);
        assert(first_page.at(0).at("interval").state == bigip::FieldState::known);
        return first_page.next();
    }();
    assert(cursor);
    bool foreign_cursor = false;
    try {
        scans.second.page(1, &*cursor);
    } catch (const bigip::error &error) {
        foreign_cursor = error.code_text() == "bigip.inventory.continuation";
    }
    assert(foreign_cursor);
    const auto second_page = scans.first.page(1, &*cursor);
    assert(second_page.size() == 1 && !second_page.next());
    assert(second_page.at(0).key().name() == "/Common/second");
    const auto identity_page = scans.second.page(2);
    assert(identity_page.size() == 2 && !identity_page.next());
    assert(identity_page.at(0).fields().empty() && identity_page.at(0).key().name() == "/Common/probe");
    bool duplicate = false;
    try {
        bigip::InventorySnapshot::from({std::cref(inventory), std::cref(inventory)});
    } catch (const bigip::error &error) {
        duplicate = error.code_text() == "bigip.inventory.duplicate";
    }
    assert(duplicate);

    const auto refresh_views = [&] {
        auto set = [&] {
            const auto driver = bigip::Driver::rest(Connection::exchange(device));
            return driver.inventory_set({{"site", "ltm/monitor/http", "Common", {"interval"}, 2, 2}});
        }();
        const bigip::InventoryScope monitors{"ltm/monitor/http", "Common"};
        const auto projection = set.projection(monitors);
        assert(projection.size() == 2 && projection.member() == "machineId:lab");
        auto before = set.snapshot();
        set.refresh({});
        const bigip::InventoryQuery query{"ltm/monitor/http", "Common"};
        assert(before.scan(query).shares_revision(set.snapshot().scan(query)));
        set.refresh({monitors});
        return std::make_pair(std::move(before), set.snapshot());
    }();
    const bigip::InventoryQuery refresh_query{"ltm/monitor/http", "Common"};
    const auto before_refresh = refresh_views.first.scan(refresh_query);
    const auto after_refresh = refresh_views.second.scan(refresh_query);
    assert(!before_refresh.shares_revision(after_refresh));
    assert(before_refresh.page(2).size() == 2 && after_refresh.page(2).size() == 2);

    assert(device.use_count() == 1); // the library released the driver
    bool refused = false;
    try {
        Connection::exchange(std::shared_ptr<bigip::Exchange>());
    } catch (const std::invalid_argument &) {
        refused = true;
    }
    assert(refused);
}
