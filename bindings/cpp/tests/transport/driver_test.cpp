// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#undef NDEBUG
#include <cassert>
#include <functional>
#include <type_traits>

// This program uses older calls. They go in the next minor version: use Transaction::secret.
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic ignored "-Wdeprecated-declarations"
#endif

static const std::string secret = "sentinel-hunter2";
static const bigip::SecretToken probe{"checkout-probe"};

// A device in memory that has one monitor.
class Device : public bigip::RestDriver {
public:
    std::function<void()> before_answer = [] {};
    std::string shown = "$M$ab$sealed", change;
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
        assert(request.target == "/mgmt/tm/ltm/monitor/http/~Common~probe");
        if (request.method == "PATCH") change = request.body;
        return answer(R"({"kind":"tm:ltm:monitor:http:httpstate","name":"probe","fullPath":"/Common/probe")" +
                      (change.empty() ? "" : ",\"password\":\"" + shown + '"') + '}');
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

static bigip::SecretReason reason(const bigip::Writer &writer) {
    try {
        writer.write_secret("ltm monitor http", "/Common/probe", "password", probe);
    } catch (const bigip::SecretError &error) {
        assert(std::string(error.what()).find(secret) == std::string::npos);
        return error.reason();
    }
    return {};
}

static std::string cookies(const bigip::ReadSession &session) {
    std::string text;
    for (const auto &[name, value] : session.inspect(bigip::RestMethod::get, "/mgmt/tm/sys/version", {}).headers()) {
        if (name == "set-cookie") text += value + ';';
    }
    return text;
}

int main() {
    static_assert(std::is_abstract_v<bigip::RestDriver>);
    const auto device = std::make_shared<Device>();
    {
        const bigip::ReadSession session(device);
        assert(device.use_count() == 2 && cookies(session) == "a=1;b=\xe9;");
        const auto read = [&] { cookies(session); };
        device->before_answer = [] { throw std::out_of_range(secret); };
        assert(cause<std::out_of_range>(read) == secret);
        assert(cause<std::out_of_range>([&] { bigip::ReadSession{device}; }) == secret);
        assert(cause<std::out_of_range>([&] { bigip::Writer{device}; }) == secret);
        device->before_answer = [] {};
        device->status = 99;
        assert(cause<std::invalid_argument>(read) == "The answer of the driver has an invalid status or header");
        // The last exception does not stay for the next error.
        device->status = 200;
        bool refused = false;
        try {
            session.inspect(bigip::RestMethod::get, "not a route", {});
        } catch (const std::exception &error) {
            refused = dynamic_cast<const std::nested_exception *>(&error) == nullptr;
        }
        assert(refused);
    }
    {
        const bigip::Writer writer(device, [](const bigip::SecretLookup &) { return secret; });
        const auto state = writer.write_secret("ltm monitor http", "/Common/probe", "password", probe);
        assert(state == bigip::SecretState::encrypted && device->change == "{\"password\":\"" + secret + "\"}");
        device->shown = secret;
        assert(reason(writer) == bigip::SecretReason::not_encrypted);
        assert(reason(bigip::Writer(device)) == bigip::SecretReason::no_resolver);
        device->verifies = false;
        device->change.clear();
        assert(reason(bigip::Writer(device, [](const bigip::SecretLookup &) { return secret; })) ==
               bigip::SecretReason::not_written);
        assert(device->change.empty());
        device->verifies = true;
        device->before_answer = [] { throw std::out_of_range(secret); };
        assert(cause<std::out_of_range>([&] {
            writer.write_secret("ltm monitor http", "/Common/probe", "password", probe);
        }) == secret);
    }
    assert(device.use_count() == 1); // the library released the driver
    bool refused = false;
    try {
        bigip::ReadSession{std::shared_ptr<Device>()};
    } catch (const std::invalid_argument &) {
        refused = true;
    }
    assert(refused);
}
