// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "../../bigip.hpp"

#undef NDEBUG
#include <cassert>

namespace {

// A device in memory. It keeps the last command, and gives one answer to each.
struct Device : bigip::Exchange {
    std::string answer, command;
    int commands = 0;

    bigip::RestAnswer send(const bigip::RestMessage &request) override {
        if (request.target == "/mgmt/tm/sys/version") {
            return {200, {}, R"({"entries":{"version":{"nestedStats":{"entries":{"Version":{"description":"21.1.0.4"},"Build":{"description":"0.0.3"}}}}}})"};
        }
        if (request.target == "/mgmt/tm/cm/device") return {200, {}, R"({"items":[{"selfDevice":true,"machineId":"lab"}]})"};
        assert(request.method == "POST" && request.target == "/mgmt/tm/util/bash");
        command = request.body;
        ++commands;
        if (answer.empty()) throw std::logic_error("offline");
        return {200, {}, R"({"kind":"tm:util:bash:runstate","command":"run","commandResult":")" + answer + "\"}"};
    }

    bool got(std::string_view text) const { return command.find(text) != std::string::npos; }
};

// A merge sends `load sys config merge from-terminal` as tmsh input, which goes to the device in
// base64. This is the base64 form of its first 33 bytes.
const std::string MERGE = "bG9hZCBzeXMgY29uZmlnIG1lcmdlIGZyb20tdGVybWlu";
const std::string DONE = R"(\n__bigip_shell_status=0\n)";
const std::string POOL_BODY = R"([api-status-warning] ltm/pool is deprecated\nltm pool web {\n    load-balancing-mode round-robin\n    members none\n}\n)";
const std::string POOL = POOL_BODY + DONE;

// The delivery of the failure of a change. Its record never has the secret.
template <typename Change>
std::string delivery(Change change) {
    try {
        change();
    } catch (const bigip::error &error) {
        assert(error.record().find("hunter2") == std::string::npos);
        return error.delivery();
    }
    assert(!"the change succeeded");
    return {};
}

}

int main() {
    using bigip::TmshCommand, bigip::TmshMode, bigip::TmshQuery, bigip::TmshVerb;
    using Block = std::vector<bigip::TmshArgument>;
    const auto device = std::make_shared<Device>();
    using bigip::transport::Connection;
    const auto driver = bigip::Driver::tmsh(
        Connection::shell_over_rest(Connection::exchange(std::shared_ptr<bigip::Exchange>(device))));
    auto providers = bigip::Providers::in_memory();
    providers.secrets(bigip::SecretSource([](const bigip::SecretLookup &) {
        return std::optional<bigip::SecretValue>("sentinel-hunter2");
    }));
    const auto writer = driver.writer({&providers}).within(std::chrono::seconds(90));

    device->answer = POOL;
    const auto pool = TmshQuery::list("ltm pool").named("/Common/web");
    {
        const auto output = driver.read(pool);
        assert(device->got("tmsh -q list ltm pool /Common/web all-properties"));
        assert(output.warnings == std::vector<std::string>{"ltm/pool is deprecated"});
        assert(output.options == std::vector<std::string>{"all-properties"});
        assert(output.entries && output.entries->size() == 1);
        const auto &entry = output.entries->front();
        assert(entry.header == "ltm pool web" && entry.name == "/Common/web");
        assert(entry.settings.size() == 2 && entry.settings[1] == std::make_pair(std::string("members"), std::string("none")));
    }
    driver.read(TmshQuery::show("ltm pool").matching("/Common/w*").argument("members"));
    assert(device->got("raw field-fmt members"));
    driver.read(TmshQuery::list("ltm pool").in_folder("/Common").without_defaults());
    assert(device->got("cd /Common; list ltm pool recursive"));
    driver.read(TmshQuery::help("ltm pool"));
    assert(device->got("tmsh -q help ltm pool"));

    const auto modify = TmshCommand(TmshVerb::modify, "ltm pool").named("/Common/web").argument("members")
        .argument("add").argument(Block{"192.0.2.1:80", Block{"description", "two words"}});
    device->answer = "done" + DONE;
    assert(writer.run(modify) == "done");
    assert(device->got("modify ltm pool /Common/web members add '{' 192.0.2.1:80 '{' description"));
    writer.run(TmshCommand(TmshVerb::delete_, "ltm pool").matching("/Common/w*"));
    assert(device->got("cd /Common; delete ltm pool"));
    writer.run(TmshCommand::reboot());
    assert(device->got("tmsh -q reboot"));
    writer.run(TmshCommand::shutdown());
    assert(device->got("tmsh -q shutdown"));
    writer.run(TmshCommand::to_file(TmshQuery::show("sys connection"), "connections"));
    assert(device->got("show sys connection save-to-file connections"));
    writer.transaction({modify}, TmshMode::validate);
    assert(device->got("base64 -d"));
    writer.merge("ltm data-group internal /Common/a {\n}\n", TmshMode::apply);
    assert(device->got(MERGE));

    device->answer = POOL;
    int before = device->commands;
    assert(!writer.edit("ltm pool", "/Common/web", TmshMode::apply, [](const std::string &text) { return text; }));
    assert(device->commands == before + 1 && device->got("list ltm pool /Common/web"));
    assert(writer.edit("ltm pool", "/Common/web", TmshMode::apply, [](const std::string &text) { return text + "\n"; }));
    assert(device->commands == before + 3 && device->got(MERGE));

    device->answer = R"(01020036:3: not found\n\n__bigip_shell_status=1\n)";
    assert(delivery([&] { writer.run(modify); }) == "answered");
    // The failure is that of the read, which changed nothing.
    assert(delivery([&] { writer.edit("ltm pool", "a", TmshMode::apply, [](auto &text) { return text; }); }) !=
           "maybe-delivered");
    device->answer.clear();
    try {
        writer.run(modify);
        assert(!"the change succeeded");
    } catch (const bigip::error &error) {
        assert(error.delivery() == "maybe-delivered");
        try {
            std::rethrow_if_nested(error);
            assert(!"the error of the driver is lost");
        } catch (const std::logic_error &cause) {
            assert(std::string(cause.what()) == "offline");
        }
    }
    before = device->commands;
    for (const auto &command : {
             TmshCommand(TmshVerb::modify, "ltm monitor http").named("p").argument("password").argument(bigip::SecretToken{"probe"}),
             TmshCommand(TmshVerb::delete_, "ltm pool").named("all"),
             TmshCommand(TmshVerb::create, "ltm pool; reboot"),
         }) {
        assert(delivery([&] { writer.run(command); }) == "not-sent");
    }
    assert(delivery([&] { writer.transaction({}, TmshMode::apply); }) == "not-sent");
    assert(device->commands == before);
}
