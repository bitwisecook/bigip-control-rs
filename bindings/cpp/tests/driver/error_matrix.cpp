// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Fails one exchange of the program in each way, for bindings/tests/test_error_matrix.py.

#include "cpp/bigip.hpp"

#include <atomic>
#include <iostream>
#include <memory>
#include <sstream>
#include <stdexcept>
#include <string>
#include <utility>

static const std::string POOL = "/P/checkout";
static const std::string WEB1 = "/P/web1:8443";

class Faulty : public bigip::Exchange {
  public:
    Faulty(const bigip::FixtureDevice &lab, bool reads, bool apply, std::uint16_t status, std::string body)
        : lab_(lab), method_(reads ? "GET" : "PATCH"), path_(reads ? "/mgmt/tm/ltm/pool" : "/mgmt/tm/transaction/"),
          apply_(apply), status_(status), body_(std::move(body)) {}

    bigip::RestAnswer send(const bigip::RestMessage &request) override {
        if (request.method != method_ || request.target.find(path_) == std::string_view::npos) {
            return lab_.answer(request);
        }
        ++sends;
        if (apply_)
            lab_.answer(request);
        if (status_ == 0)
            throw std::runtime_error("no reply");
        return {status_, {{"Content-Type", "application/json"}}, body_};
    }

    std::atomic<int> sends{0};

  private:
    const bigip::FixtureDevice &lab_;
    std::string method_, path_;
    bool apply_;
    std::uint16_t status_;
    std::string body_;
};

template <typename Work> static std::string result(Work work) {
    try {
        return work();
    } catch (const bigip::error &error) {
        return error.kind() + ',' + error.class_name() + ',' + error.code_text() + ',' + error.delivery() + ',' +
               error.retry() + ',' + (error.retryable() ? "true" : "false");
    }
}

static std::string ended(const bigip::Outcome &outcome) { return outcome.committed() ? "committed" : "unchanged"; }

static void write_case(const bigip::Adaptor &adaptor, const bigip::Device &device, const bigip::FixtureDevice &lab) {
    auto tx = device.transaction();
    tx.set(device.key("ltm/pool", POOL), {"members", WEB1, "ratio"}, 5);
    tx.load();
    std::cout << "\tresult=" << result([&] { return ended(tx.commit()); })
              << "\tapplied=" << (lab.ratio(POOL, WEB1) == 5 ? "true" : "false");
    const auto run = tx.run().value();
    const auto state = run.status().state;
    std::cout << "\tstate=" << state;
    if (state != "in-doubt")
        return;
    adaptor.recover();
    const auto later = adaptor.run(run.id());
    std::cout << "\trecovered=" << result([&] { return ended(later.outcome()); })
              << "\trecovered_state=" << later.status().state;
}

static void read_case(const bigip::Device &device) {
    const auto pool = device.key("ltm/pool", POOL);
    std::cout << "\tresult=" << result([&]() -> std::string {
        const auto view = device.load(pool);
        const auto presence = view.at(pool).presence();
        return presence == bigip::Presence::present  ? "present"
               : presence == bigip::Presence::absent ? "absent"
                                                     : "unknown";
    });
}

int main() {
    for (std::string line; std::getline(std::cin, line);) {
        std::istringstream fields(line);
        std::string name, action, status, body;
        std::getline(fields, name, '\t');
        std::getline(fields, action, '\t');
        std::getline(fields, status, '\t');
        std::getline(fields, body, '\t');
        const bool reads = name.rfind("rest-read/", 0) == 0;
        const auto lab = bigip::FixtureDevice::pool(POOL, {{WEB1, 2}});
        const auto exchange = std::make_shared<Faulty>(lab, reads, action == "apply",
                                                       static_cast<std::uint16_t>(std::stoul(status)), body);
        bigip::Drivers drivers;
        drivers.add("east-a", bigip::Driver::rest(bigip::transport::Connection::exchange(exchange)));
        const auto adaptor = bigip::Adaptor::open(drivers);
        const auto device = adaptor.device("east-a");
        std::cout << name;
        if (reads)
            read_case(device);
        else
            write_case(adaptor, device, lab);
        std::cout << "\tsends=" << exchange->sends << '\n';
    }
}
