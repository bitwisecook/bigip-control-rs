// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"
#include "../../../tests/connection_lookup_fixture.h"

#undef NDEBUG
#include <cassert>
#include <functional>
#include <thread>
#include <type_traits>

static const std::string secret = "sentinel-hunter2";

// An in-process device for inspecting responses and callback failures.
class Device : public bigip::Exchange {
public:
    std::function<void()> before_answer = [] {};
    std::uint16_t status = 200;
    int lookups = 0;
    bool wrong_origin = false;
    unsigned rrd_reads = 0;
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
        if (request.target == CONNECTION_LOOKUP_TARGET) {
            ++lookups;
            return answer(wrong_origin ? CONNECTION_LOOKUP_REPLY("8444") : CONNECTION_LOOKUP_REPLY("8443"));
        }
        if (request.target == "/mgmt/tm/util/bash") {
            assert(request.method == "POST");
            const std::string body(request.body.begin(), request.body.end());
            assert(body.find("rrdtool fetch /var/rrd/throughput AVERAGE --resolution 60") != std::string::npos);
            ++rrd_reads;
            return answer(R"({"kind":"tm:util:bash:runstate","commandResult":"tput_bytes_in tput_bytes_out\n1700000040: 0 -nan\n1700000100: 1.5 2\n\n__bigip_shell_status=0\n"})");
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

static void check_log_evidence() {
    using bigip::LogKind;
    using bigip::LogSource;
    const auto batch = [] {
        bigip::LogReader reader({LogSource::audit, "site", {"machineId:lab", "21.1.0.4", "0.0.3"}});
        const std::string_view message = "Dec 28 04:14:30 foreign-host notice tmsh[4]: "
            "01420002:5: AUDIT - pid=4 status=[Command OK] cmd_data=modify ltm pool "
            "/Common/backend description never-retained\n";
        const auto half = message.size() / 2;
        assert(reader.push(message.substr(0, half), 21).evidence.empty());
        const auto evidence = reader.push(message.substr(half), 22);
        std::string large(16 * 1024, 'x');
        assert(reader.push(large, 23).evidence.empty());
        const auto gap = reader.push("overflow\n", 24);
        assert(gap.evidence.size() == 1 && gap.evidence.front().kind == LogKind::oversize_frame);
        assert(!gap.evidence.front().code && !gap.evidence.front().pool && !gap.evidence.front().member);
        assert(reader.push(message.substr(0, half), 25).evidence.empty());
        const auto interrupted = reader.interrupted(26);
        assert(interrupted.evidence.size() == 1 && interrupted.evidence.front().kind == LogKind::interrupted);
        assert(reader.push(message.substr(half), 27).evidence.empty());
        assert(reader.push(message, 28).evidence.size() == 1);
        return evidence;
    }();
    assert(batch.origin.source == LogSource::audit && batch.origin.authority == "site");
    assert(batch.origin.device.member == "machineId:lab" && batch.origin.device.build == "0.0.3");
    assert(batch.received_at_ms == 22 && batch.evidence.size() == 1);
    const auto &event = batch.evidence.front();
    assert(event.kind == LogKind::modified && event.code == "01420002");
    assert(event.pool == "/Common/backend" && !event.member);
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

struct Snapshot final : bigip::RrdArchiveProvider {
    static constexpr char raw[] = "RRD\0" "0003\0snapshot";
    bigip::RrdArchiveOrigin expected{"east", {"machineId:lab", "21.1.0.4", "0.0.3"}, "boot-1"};
    std::thread::id thread = std::this_thread::get_id();
    bool fail = false;
    int observations = 0;
    int copies = 0;

    bigip::RrdArchiveOrigin origin() override {
        assert(std::this_thread::get_id() == thread);
        ++observations;
        return expected;
    }

    bigip::RrdReceipt copy(const bigip::RrdArchiveOrigin &origin, const bigip::RrdArchiveRequest &request,
                           bigip::RrdArchiveWriter &writer) override {
        assert(std::this_thread::get_id() == thread);
        ++copies;
        if (fail) throw std::out_of_range(secret);
        assert(origin.authority == expected.authority && origin.boot_id == expected.boot_id);
        assert(request.dataset == bigip::RrdDataset::connections);
        const auto size = sizeof(raw) - 1;
        assert(request.max_bytes == size && writer.active());
        assert(writer.append(reinterpret_cast<const std::uint8_t *>(raw), size));
        return {origin, request.dataset, bigip::RrdConsistency::coordinated_read, size,
                "bdded778bbdfb47a8e0576ce23a7f72a84694d1b01f50071820b93d3594a7426"};
    }
};

static void check_raw_rrd_archive() {
    const auto rest = std::make_shared<Device>();
    rest->before_answer = [] { assert(false && "archive should use the snapshot provider"); };
    auto archive = [&] {
        bigip::Drivers drivers;
        drivers.add("east", bigip::Driver::rest(bigip::transport::Connection::exchange(rest)));
        const auto adaptor = bigip::Adaptor::open(drivers);
        const auto device = adaptor.device("east");
        Snapshot source;
        const bigip::RrdArchiveRequest request{bigip::RrdDataset::connections, sizeof(Snapshot::raw) - 1};
        source.fail = true;
        assert(cause<std::out_of_range>([&] { device.rrd_archive(source.expected, request, source); }) == secret);
        source.fail = false;
        const bigip::Call call;
        auto found = device.rrd_archive(source.expected, request, source, call);
        assert(source.observations == 3 && source.copies == 2);
        return found;
    }();
    assert(archive.receipt.origin.device.member == "machineId:lab");
    assert(archive.receipt.consistency == bigip::RrdConsistency::coordinated_read);
    assert(archive.bytes.size() == sizeof(Snapshot::raw) - 1);
    assert(std::equal(archive.bytes.begin(), archive.bytes.end(), Snapshot::raw));
}

int main() {
    check_rrd_history();
    check_raw_rrd_archive();
    check_log_evidence();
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
    const auto search = [&] {
        const auto snapshot = bigip::InventorySnapshot::from({std::cref(inventory)});
        using Search = bigip::InventorySearchQuery;
        return snapshot.search({{Search::Name{"prbe", 1}, Search::Field{"interval", bigip::Value(5)}},
                                "ltm/monitor/http", "Common", std::vector<std::string_view>{}});
    }();
    const auto matches = search.page(2);
    assert(matches.size() == 1 && !search.has_coverage() && !matches.next());
    assert(matches.at(0).key().name() == "/Common/probe" && matches.at(0).fields().empty());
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
