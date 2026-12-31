// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"
#include "../../../tests/connection_lookup_fixture.h"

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
    unsigned rrd_reads = 0;
    int lookups = 0;
    bool wrong_origin = false;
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
        if (request.target == "/mgmt/tm/util/bash") {
            assert(request.method == "POST");
            const std::string body(request.body.begin(), request.body.end());
            assert(body.find("rrdtool fetch /var/rrd/throughput AVERAGE --resolution 60") != std::string::npos);
            ++rrd_reads;
            return answer(R"({"kind":"tm:util:bash:runstate","commandResult":"tput_bytes_in tput_bytes_out\n1700000040: 0 -nan\n1700000100: 1.5 2\n\n__bigip_shell_status=0\n"})");
        }
        if (request.target == CONNECTION_LOOKUP_TARGET) {
            ++lookups;
            return answer(wrong_origin ? CONNECTION_LOOKUP_REPLY("8444") : CONNECTION_LOOKUP_REPLY("8443"));
        }
        if (request.target == "/mgmt/tm/ltm/monitor/http?"
            "%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition"
            "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0") {
            return answer(R"({"kind":"tm:ltm:monitor:http:httpcollectionstate","totalItems":1,)"
                          R"("items":[{"name":"probe","partition":"Common","fullPath":"/Common/probe",)"
                          R"("generation":12,"interval":5}]})");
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

static void check_rrd_history() {
    const auto device = std::make_shared<Device>();
    const bigip::RrdQuery query{bigip::RrdDataset::throughput, 1700000000, 1700000110, 60};
    const auto sample = [&] {
        const auto driver = bigip::Driver::rest(bigip::transport::Connection::exchange(device));
        unsigned requests = 0;
        device->before_answer = [&] { ++requests; };
        bool refused = false;
        try {
            driver.rrd_history({bigip::RrdDataset::throughput, 1700000110, 1700000000, 60});
        } catch (const bigip::invalid_error &error) {
            refused = error.code_text() == "bigip.rrd.query";
        }
        assert(refused && requests == 0);
        auto result = driver.rrd_history(query);
        device->before_answer = [] {};
        return result;
    }();
    assert(device.use_count() == 1 && device->rrd_reads == 1);
    assert(sample.device.member == "machineId:lab" && sample.device.version == "21.1.0.1");
    assert(sample.query.dataset == query.dataset && sample.query.start == query.start && sample.query.end == query.end);
    assert(sample.query.resolution == 60 && sample.read_started_at_ms > 0 && sample.observed_step_seconds == 60);
    assert(sample.columns[0] == "tput_bytes_in" && sample.columns[1] == "tput_bytes_out");
    assert(sample.rows.size() == 2 && sample.rows[0].unix_seconds == 1700000040);
    assert(sample.rows[0].values[0] == 0 && !sample.rows[0].values[1]);
    assert(sample.rows[1].values[0] == 1.5 && sample.rows[1].values[1] == 2);
}

static void check_connection_lookup() {
    const auto device = std::make_shared<Device>();
    const auto driver = bigip::Driver::rest(bigip::transport::Connection::exchange(device));
    bigip::IPv6Address ip{0x20, 0x01, 0x0d, 0xb8};
    ip.back() = 0x80;
    const bigip::ConnectionLookup query{{{bigip::ConnectionEnd::client, ip, 7, 4321},
        {bigip::ConnectionEnd::origin, std::nullopt, std::nullopt, 8443}}, 10};

    const auto sample = driver.lookup_connections(query);
    assert(sample.device.member == "machineId:lab" && sample.read_started_at && device->lookups == 1);
    assert(sample.query.max_rows == 10 && sample.query.filters.size() == 2 && sample.connections.size() == 1);
    const auto &client = sample.query.filters.at(0);
    const auto &origin = sample.query.filters.at(1);
    assert(client.end == bigip::ConnectionEnd::client && client.ip &&
           std::get<bigip::IPv6Address>(*client.ip) == ip && client.route_domain == 7 && client.port == 4321);
    assert(origin.end == bigip::ConnectionEnd::origin && !origin.ip && !origin.route_domain && origin.port == 8443);
    const auto &row = sample.connections.front();
    assert(row.client.route_domain == 7 && row.origin && row.origin->port == 8443);
    assert(row.client_leg.bytes_received == UINT64_C(9007199254740993));

    device->wrong_origin = true;
    bool refused = false;
    try {
        driver.lookup_connections(query);
    } catch (const bigip::integrity_error &error) {
        refused = error.code_text() == "bigip.rest.reply";
    }
    assert(refused && device->lookups == 2);
}

int main() {
    check_rrd_history();
    check_connection_lookup();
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
    assert(inventory.size() == 1 && inventory.read_at_ms() > 0);
    const auto row = inventory.at(0);
    assert(row.key().name() == "/Common/probe" && row.revision() == 12);
    assert(row.fields().size() == 1 && row.differences().empty());
    assert(std::get<std::int64_t>(row.at("interval").value.variant()) == 5);
    bool outside = false;
    try {
        inventory.at(1);
    } catch (const std::out_of_range &) {
        outside = true;
    }
    assert(outside);
    assert(device.use_count() == 1); // the library released the driver
    bool refused = false;
    try {
        Connection::exchange(std::shared_ptr<bigip::Exchange>());
    } catch (const std::invalid_argument &) {
        refused = true;
    }
    assert(refused);
}
