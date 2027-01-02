// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#undef NDEBUG
#include <algorithm>
#include <cassert>
#include <filesystem>
#include <fstream>
#include <iterator>
#include <map>

using bigip::transport::Connection;

static const std::string GROUP = "/Common/pair";
static const bigip::ConfigSyncRevision NEW{"/Common/a", 9, 7, 7721504115610505324};
static const bigip::ConfigSyncRevision OLD{"/Common/a", 8, 7, 7721504115610505323};
static const bigip::ConfigSyncTarget TARGET{GROUP, {{"a", "/Common/a"}, {"b", "/Common/b"}}, NEW};

static std::string text_of(const std::string &path) {
    std::ifstream file(path, std::ios::binary);
    assert(file);
    return {std::istreambuf_iterator<char>(file), {}};
}

template <typename Items, typename Test>
static const auto &the(const Items &items, Test test) {
    const auto found = std::find_if(items.begin(), items.end(), test);
    assert(found != items.end());
    return *found;
}

template <typename Action>
static std::string code_of(Action action) {
    try {
        action();
    } catch (const bigip::error &error) {
        assert(error.message().find("hidden") == std::string::npos);
        return error.code_text();
    }
    return "";
}

// Answers from the lines of replies.tsv: the method, the path, the status and the body.
static Connection replies(const std::string &path) {
    std::map<std::string, std::pair<int, std::string>> replies;
    std::ifstream file(path);
    for (std::string method, target, status, body; std::getline(file, method, '\t') &&
         std::getline(file, target, '\t') && std::getline(file, status, '\t') && std::getline(file, body);) {
        replies[method + " " + target] = {std::stoi(status), body};
    }
    return Connection::exchange([replies](const bigip::RestMessage &request) -> bigip::RestAnswer {
        const std::string target(request.target);
        const auto &[status, body] = replies.at(std::string(request.method) + " " + target.substr(0, target.find('?')));
        return {static_cast<std::uint16_t>(status), {{"Content-Type", "application/json"}}, body};
    });
}

static void onboarding_gives_its_scope_and_its_values(const std::string &fixtures) {
    bigip::Drivers drivers;
    drivers.add("east", bigip::Driver::rest(replies(fixtures + "/replies.tsv")));
    const auto adaptor = bigip::Adaptor::open(drivers);
    const auto device = adaptor.device("east");
    const auto document = text_of(fixtures + "/document.json");

    const auto preview = device.onboarding_preview(document);
    assert(preview.previous_state == "empty" && preview.previous.empty());
    assert(preview.possible_restores && preview.possible_restores->empty());
    assert(preview.observed_state == "inspected" && !preview.observed.empty() && !preview.refusal_code);
    assert((preview.known_classes == std::vector<std::string>{"License", "VLAN"}));
    const auto &vlan = the(preview.requested, [](const auto &entry) { return entry.class_id == "VLAN"; });
    assert(vlan.name == "internal" && (vlan.properties == std::vector<std::string>{"mtu", "tag"}));
    const auto &removed = the(preview.side_effects, [](const auto &effect) { return effect.kind == "remove"; });
    assert(removed.class_id == "VLAN" && removed.name == "spare" && removed.text.find("spare") != std::string::npos);

    const auto json = device.onboarding_changes_json(document);
    assert(json.find("fixture-document-value") == std::string::npos);
    const auto changes = bigip::OnboardingChanges::parse(json);
    const auto &mtu = the(changes.fields, [](const auto &field) { return field.field == "mtu"; });
    assert(mtu.key && mtu.key->kind() == "net/vlan" && mtu.key->name() == "/Common/internal");
    assert(mtu.effect == "change" && !mtu.reason && mtu.paths.at(0) == "/Common/internal/mtu");
    assert(mtu.now && mtu.now->state == bigip::FieldState::known && mtu.now->value == bigip::Value(1500));
    assert(mtu.after && mtu.after->value == bigip::Value(9000));
    the(changes.unmapped, [](const auto &one) { return one.class_id == "License"; });
}

static void a_stored_preview_keeps_each_kind_of_effect() {
    const auto preview = bigip::OnboardingPreview::parse(R"({"requested":[{"class":"Tenant","name":null,
        "properties":["hostname"]}],"previous":{"state":"unknown"},"observed":{"state":"refused",
        "code":"bigip.onboarding.inspect","reasons":["one","two"]},"known_classes":[],"possible_restores":null,
        "side_effects":[{"kind":"module","module":"gtm","from":"none","to":"nominal","text":"module gtm"},
        {"kind":"other-communities","device":2,"document":1,"text":"communities"}],"side_effects_known":false,
        "unknown_variables":["no.such"],"wrong_variables":{"ui.advisory.color":"not permitted"}})");
    assert(!preview.requested[0].name && !preview.possible_restores);
    assert(preview.refusal_code == "bigip.onboarding.inspect" && preview.refusal_reasons.size() == 2);
    assert(preview.side_effects[0].module == "gtm" && preview.side_effects[0].to == "nominal");
    assert(preview.side_effects[1].device == 2 && preview.side_effects[1].document == 1);
    assert(preview.unknown_variables[0] == "no.such" && preview.wrong_variables.at("ui.advisory.color") == "not permitted");
}

static std::string json_of(const bigip::ConfigSyncRevision &revision) {
    return R"({"originator":")" + revision.originator + R"(","id":)" + std::to_string(revision.id) +
           R"(,"device_data_id":)" + std::to_string(revision.device_data_id) + R"(,"timestamp":)" +
           std::to_string(revision.timestamp) + "}";
}

static std::string quoted(const std::string &text) {
    std::string made = "\"";
    for (const char letter : text) {
        if (letter == '\n') made += "\\n";
        else if (letter == '"') made += "\\\"";
        else if (letter == '\\') made += "\\\\";
        else made += letter;
    }
    return made + "\"";
}

// One device of the pair, which sees the commit that each device has.
static Connection peer(const std::string &name, const bigip::ConfigSyncRevision &other) {
    return Connection::shell_over_rest(Connection::exchange([=](const bigip::RestMessage &request) -> bigip::RestAnswer {
        assert(request.method == "POST" && request.target == "/mgmt/tm/util/bash");
        const auto row = [](const std::string &device, const bigip::ConfigSyncRevision &revision) {
            return R"({"group":")" + GROUP + R"(","device":")" + device + R"(","revision":)" + json_of(revision) + "}";
        };
        const auto report = R"({"groups":)" + quoted("cm device-group " + GROUP + " {\n auto-sync disabled\n"
            " full-load-on-sync false\n type sync-failover\n devices {\n /Common/a { }\n /Common/b { }\n }\n}") +
            R"(,"devices":)" + quoted("cm device /Common/" + name + " {\n self-device true\n}\n") +
            R"(,"rows":[)" + row("/Common/a", NEW) + "," + row("/Common/b", other) + "]}";
        const auto output = quoted(report + "\n\n__bigip_shell_status=0\n\n__bigip_shell_status=0\n");
        return {200, {{"Content-Type", "application/json"}},
                R"({"kind":"tm:util:bash:runstate","commandResult":)" + output + "}"};
    }, true));
}

static bigip::Adaptor pair(const bigip::ConfigSyncRevision &other, const std::string &journal) {
    bigip::Drivers drivers;
    for (const std::string name : {"a", "b"}) drivers.add(name, bigip::Driver::tmsh(peer(name, other)));
    return bigip::Adaptor::open(drivers, bigip::Providers::journal(journal));
}

static void a_push_has_its_intent_its_evidence_and_its_record(const std::string &folder) {
    const bigip::ConfigSyncIntent intent{"a", OLD, TARGET};
    {
        const auto adaptor = pair(OLD, folder + "/behind");
        const auto group = adaptor.device("b").config_sync_group(GROUP);
        assert(group.local == "/Common/b" && group.kind == "sync-failover" && group.auto_sync == false);
        assert(group.members.at("/Common/a") == NEW && group.members.at("/Common/b") == OLD);

        const auto preview = bigip::Estate::open(adaptor).config_sync_preview(intent);
        assert(preview.ready && preview.receiving_peers_can_save && preview.blocked.empty());
        assert(preview.intent.writer == "a" && preview.intent.previous == OLD);
        assert(preview.intent.target.peers == TARGET.peers && preview.intent.target.expected == NEW);
        assert(!preview.evidence.converged && preview.evidence.peers.at("b").members.at("/Common/b") == OLD);
    }
    {
        auto other = OLD;
        other.originator = "/Common/b";
        const auto adaptor = pair(other, folder + "/other");
        const auto preview = bigip::Estate::open(adaptor).config_sync_preview(intent);
        assert(!preview.ready && preview.blocked.at("b") == "revision");
    }
    const auto adaptor = pair(NEW, folder + "/level");
    const auto estate = bigip::Estate::open(adaptor);
    assert(!estate.config_sync_status("run"));
    const auto record = estate.config_sync_apply("run", intent, false);
    assert(record.state == "satisfied" && !record.acknowledged && record.evidence && record.evidence->converged);
    const auto stored = estate.config_sync_status("run");
    assert(stored && stored->id == record.id && stored->intent.target.expected == NEW);
}

static void a_stored_stage_keeps_its_groups_and_its_end() {
    const auto target = TARGET.json();
    const auto stages = bigip::StageStatus::parse(R"([{"id":"s1","state":"partial","epoch":3,"decided":true,
        "participants":[{"name":"a","phase":"in-doubt"}],"first_failure":{"name":"a","code":"bigip.rest.400",
        "message":"refused"},"workload_approval":"d1","config_sync":{"a":{"before":)" + target +
        R"(,"expected":)" + json_of(NEW) + R"(,"evidence":null,"traffic_group":"/Common/traffic-group-1"}},
        "closed":{"actor":"dana","reason":"keep 6","at":1700000000}}])");
    const auto &stage = stages.at(0);
    assert(stage.epoch == 3 && stage.decided && stage.participants[0].phase == "in-doubt");
    assert(stage.first_failure && stage.first_failure->code == "bigip.rest.400" && stage.workload_approval == "d1");
    const auto &group = stage.config_sync.at("a");
    assert(group.before.group == GROUP && group.expected == NEW && !group.evidence && !group.serving);
    assert(group.traffic_group == "/Common/traffic-group-1");
    assert(stage.closed && stage.closed->at == std::chrono::system_clock::from_time_t(1700000000));
    assert(bigip::StageStatus::parse("null").empty() && bigip::StageStatus::parse("[]").empty());

    const auto outcomes = bigip::StageOutcome::parse(R"([{"name":"a","run":"r1","committed":true,"attempt":"t1",
        "audit":{"key":{"kind":"ltm/pool/members","name":"/P/n:80","parent":{"kind":"ltm/pool","name":"/P/web",
        "parent":null}},"attempt":"t1","verdict":"committed","source":"rest","revision":5,"fence_generation":null,
        "fields":[{"path":"ratio","baseline":"1","after":"2","current":"2","standing":"after"}]}}])");
    const auto &audit = outcomes.at(0).audit;
    assert(audit && audit->key.parent()->name() == "/P/web" && audit->verdict == "committed");
    assert(audit->revision == 5u && !audit->fence_generation && audit->fields.at(0).standing == "after");
}

static void a_text_of_another_report_is_refused() {
    for (const std::string json : {"", "hidden", "7", R"({"hidden":1})", R"([{"id":"hidden"}])"}) {
        assert(code_of([&] { bigip::StageStatus::parse(json); }) == "bigip.c.argument");
        assert(code_of([&] { bigip::StageOutcome::parse(json); }) == "bigip.c.argument");
        assert(code_of([&] { bigip::StagePath::parse(json); }) == "bigip.c.argument");
        assert(code_of([&] { bigip::ConfigSyncGroup::parse(json); }) == "bigip.c.argument");
        assert(code_of([&] { bigip::ConfigSyncPreview::parse(json); }) == "bigip.c.argument");
        assert(code_of([&] { bigip::ConfigSyncRecord::parse(json); }) == "bigip.c.argument");
        assert(code_of([&] { bigip::OnboardingPreview::parse(json); }) == "bigip.c.argument");
        assert(code_of([&] { bigip::OnboardingChanges::parse(json); }) == "bigip.c.argument");
        assert(code_of([&] { bigip::ObjectStatus::parse(json); }) == "bigip.c.argument");
        assert(code_of([&] { bigip::CommitAudit::parse(json); }) == "bigip.c.argument");
        assert(code_of([&] { bigip::RunEvidence::parse(json); }) == "bigip.c.argument");
        assert(code_of([&] { bigip::Statistics::parse(json); }) == "bigip.c.argument");
    }
}

// Answers a command of tmsh with the text of the first pair whose name is in the command.
static Connection shell(const std::vector<std::pair<std::string, std::string>> &answers) {
    return Connection::shell_over_rest(Connection::exchange([=](const bigip::RestMessage &request) -> bigip::RestAnswer {
        const std::string body(request.body);
        const auto &answer = the(answers, [&](const auto &one) { return body.find(one.first) != std::string::npos; });
        return {200, {{"Content-Type", "application/json"}},
                R"({"kind":"tm:util:bash:runstate","commandResult":)" +
                    quoted(answer.second + "\n__bigip_shell_status=0\n") + "}"};
    }, true));
}

static const std::pair<std::string, std::string> VERSION{
    "show sys version", "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n"};

static bigip::Adaptor edge(const bigip::Driver &driver) {
    bigip::Drivers drivers;
    drivers.add("edge", driver);
    return bigip::Adaptor::open(drivers);
}

static void the_state_of_a_device_keeps_what_is_not_known() {
    const auto entries = [](const std::string &path, const std::string &fields) {
        return R"({"entries":{"https://localhost)" + path + R"(/0":{"nestedStats":{"entries":)" + fields + "}}}}";
    };
    const auto adaptor = edge(bigip::Driver::rest(Connection::exchange(
        [=](const bigip::RestMessage &request) -> bigip::RestAnswer {
            const std::map<std::string, std::string> replies{
                {"/mgmt/tm/sys/mcp-state", R"({"phase":{"description":"running"}})"},
                {"/mgmt/tm/sys/ready",
                 R"({"configReady":{"description":"yes"},"licenseReady":{"description":"no"}})"},
                {"/mgmt/tm/sys/license", R"({"licensedVersion":{"description":"21.1.0"}})"}};
            const std::string path(request.target);
            return {200, {{"Content-Type", "application/json"}}, entries(path, replies.at(path))};
        }, true)));
    const auto device = adaptor.device("edge");
    const auto ready = device.baseline_readiness();
    assert(ready.mcp_phase == "running" && ready.config == true && ready.license == false && !ready.provision);
    assert(ready.configuration_ready);
    const auto licence = device.license_status();
    assert(licence.licensed_version == "21.1.0" && !licence.platform_id && !licence.license_end_date);
    assert(device.provisioning("gtm", "nominal", "module").request_id() == "module");
    assert(code_of([&] { device.provisioning("gtm", "hidden"); }).find("bigip.") == 0);
}

static void a_first_password_is_tried_and_replaced() {
    const auto connection = Connection::exchange([](const bigip::RestMessage &request) -> bigip::RestAnswer {
        assert(request.method == "GET" && request.target == "/mgmt/tm/sys/version");
        return {401, {}, R"({"code":401,"message":"Authentication failed: Password expired. )"
                         R"(Update password via /mgmt/shared/authz/users."})"};
    }, true).with_account("admin");
    auto providers = bigip::Providers::in_memory();
    providers.secrets([](const bigip::SecretLookup &lookup) -> std::optional<bigip::SecretValue> {
        if (lookup.location != "bootstrap") return std::nullopt;
        return std::string("dummy-password");
    });
    bigip::Drivers drivers;
    drivers.add("edge", bigip::Driver::rest(connection));
    const auto adaptor = bigip::Adaptor::open(drivers, providers);
    const auto device = adaptor.device("edge");
    const auto contact = device.first_contact({"bootstrap"});
    assert(contact.state == "expired" && contact.http_status == 401);
    const auto preview = device.first_contact_password({"bootstrap", std::nullopt, "v1"},
                                                       {"replacement", std::nullopt, "v2"}).preview();
    assert(preview.ready() && preview.irreversible().size() == 1);
}

static void network_lists_go_to_a_device_and_come_back() {
    const auto adaptor = edge(bigip::Driver::tmsh(shell({VERSION,
        {"list /sys dns all-properties", "sys dns {\n name-servers none\n search { old.example }\n}\n"},
        {"list /sys ntp all-properties", "sys ntp {\n servers { 192.0.2.1 time.example }\n}\n"}})));
    const auto device = adaptor.device("edge");
    const auto dns = device.dns_settings();
    assert(dns.name_servers && dns.name_servers->empty());
    assert((dns.search == std::vector<std::string>{"old.example"}));
    assert((device.ntp_settings().servers == std::vector<std::string>{"192.0.2.1", "time.example"}));

    auto change = device.network_baseline(bigip::DnsSettings{std::nullopt, std::vector<std::string>{}}, "search");
    change.load();
    const auto preview = change.preview();
    assert(preview.blockers().empty());
    assert(preview.json().find(R"("footprint":["device.management.dns.search"])") != std::string_view::npos);
    assert(code_of([&] { device.network_baseline(bigip::NtpSettings{}); }).find("bigip.") == 0);
}

static void software_has_its_images_and_its_volumes() {
    const std::string image = "BIGIP-21.1.0.4.0.0.3.iso";
    const auto adaptor = edge(bigip::Driver::tmsh(shell({VERSION,
        {"list /sys software image", "sys software image " + image +
            " {\n build 0.0.3\n product BIG-IP\n verified yes\n version 21.1.0.4\n}\n"},
        {"show /sys software status field-fmt",
            "sys software status HD1.1 {\n active yes\n build 0.0.3\n product BIG-IP\n status complete\n"
            " version 21.1.0.4\n volume HD1.1\n}\nsys software status HD1.2 {\n active no\n build none\n"
            " product none\n status complete\n version none\n volume HD1.2\n}\n"}})));
    const auto device = adaptor.device("edge");
    const auto software = device.software_inventory();
    const bigip::SoftwareRelease release{"BIG-IP", "21.1.0.4", "0.0.3"};
    assert(software.images.at(0).name == image && software.images[0].verified == true);
    assert(software.images[0].release == release && software.volumes.at(0).release == release);
    const auto &spare = software.volumes.at(1);
    assert(spare.name == "HD1.2" && spare.active == false && !spare.release && spare.empty);

    auto change = device.software_install(image, std::string(64, 'a'), spare.name);
    change.load();
    assert(change.preview().blockers().empty());
}

static void a_run_has_its_audit_its_evidence_and_its_end() {
    const std::string name = "/P/web", member = "/P/web1:8080";
    const auto lab = bigip::FixtureDevice::pool(name, {{member, 2}});
    const auto adaptor = edge(bigip::Driver::rest(Connection::fixture(lab)));
    const auto device = adaptor.device("edge");
    const auto pool = device.key("ltm/pool", name);
    const auto draft = [&] {
        auto change = device.transaction("ratio");
        change.set(pool, {"members", member, "ratio"}, 5);
        return change;
    };
    auto change = draft();
    assert(!change.find_run());
    change.set_audit("always");
    change.load();
    const auto audit = change.commit().audit();
    assert(audit && audit->verdict == "committed" && audit->key.name() == name && !audit->fields.empty());
    const auto run = adaptor.run_for_request("ratio");
    auto again = draft();
    const auto found = again.find_run();
    assert(found && found->id() == run.id() && !run.status().closed);
    assert(code_of([&] { run.review(); }) == "bigip.run.not-closable");
    assert(code_of([&] { run.close("0", "dana", " "); }) == "bigip.run.closure");

    const auto evidence = bigip::RunEvidence::parse(R"({"run":"r1","target":{"kind":"sys/application/service",
        "name":"/P/shop.app/shop","parent":null},"present":[{"object":{"kind":"ltm/pool","name":"/P/web",
        "parent":null},"generation":12},{"object":{"kind":"ltm/node","name":"/P/n","parent":null},
        "generation":null}],"close_after":1700000000,"digest":"d1"})");
    assert(evidence.target.name() == "/P/shop.app/shop" && evidence.present.at(0).generation == 12u);
    assert(evidence.present.at(1).key.kind() == "ltm/node" && !evidence.present[1].generation);
    assert(evidence.close_after == std::chrono::system_clock::from_time_t(1700000000) && evidence.digest == "d1");
}

int main(int count, char **arguments) {
    assert(count == 3);
    onboarding_gives_its_scope_and_its_values(arguments[1]);
    a_stored_preview_keeps_each_kind_of_effect();
    a_push_has_its_intent_its_evidence_and_its_record(arguments[2]);
    a_stored_stage_keeps_its_groups_and_its_end();
    the_state_of_a_device_keeps_what_is_not_known();
    a_first_password_is_tried_and_replaced();
    network_lists_go_to_a_device_and_come_back();
    software_has_its_images_and_its_volumes();
    a_run_has_its_audit_its_evidence_and_its_end();
    a_text_of_another_report_is_refused();
}
