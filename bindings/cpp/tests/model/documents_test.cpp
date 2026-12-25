// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The documents of fixtures/documents, in the generated headers.

#include "cpp/bigip.hpp"
#include "cpp/bigip/document/as3.hpp"
#include "cpp/bigip/document/declarative_api.hpp"
#include "cpp/bigip/document/fast.hpp"
#include "cpp/bigip/document/iapps.hpp"
#include "cpp/bigip/document/iapps_lx.hpp"
#include "cpp/bigip/document/onboarding.hpp"
#include "cpp/bigip/model/ltm.hpp"
#include "cpp/bigip/model/net.hpp"
#include "cpp/bigip/model/sys.hpp"

#undef NDEBUG
#include <cassert>
#include <fstream>
#include <iostream>
#include <sstream>
#include <string>

namespace as3 = bigip::document::as3;
namespace onboarding = bigip::document::onboarding;
namespace declarative = bigip::document::declarative_api;
namespace model = bigip::model;
using bigip::document::Document;
using bigip::document::Type;

static std::string read(const std::string &name) {
    std::ifstream file("fixtures/documents/" + name);
    assert(file);
    std::ostringstream text;
    text << file.rdbuf();
    return text.str();
}

template <typename Error, typename Call>
static std::string code_of(Call call) {
    try {
        call();
    } catch (const Error &error) {
        assert(std::string(error.message()).find("hush") == std::string::npos);
        return std::string(error.code_text());
    }
    return "no error";
}

static std::size_t count_errors(const Document &document) {
    std::size_t count = 0;
    for (const auto &finding : document.findings()) {
        assert((finding.text + finding.path).find("hush") == std::string::npos);
        count += finding.is_error;
    }
    return count;
}

static as3::ServiceHttps service_of(const Document &document) {
    const auto shop = document.root<as3::Adc>().objects().of<as3::Tenant>().at("shop");
    return shop.objects().of<as3::Application>().at("web").objects().of<as3::ServiceHttps>().at("service");
}

static void a_service_leads_to_its_certificate_and_key(const Document &document) {
    const auto tls = service_of(document).server_tls()->object<as3::TlsServer>().value();
    const auto entries = tls.certificates();
    assert(entries.size() == 1);
    const auto certificate = *entries[0].certificate();
    assert(certificate.certificate()->text() == "fixture certificate");
    assert(certificate.private_key()->text() == "fixture-hush-key" && certificate.private_key()->is_secret());
    const auto users = certificate.node().used_by();
    assert(users.size() == 1 && users[0].object == entries[0]);
    assert(users[0].path == "/shop/web/tls/certificates/0/certificate");
}

static void a_link_works_like_a_pointer(const Document &document) {
    const auto service = service_of(document);
    const auto pool = document.find<as3::Pool>("/shop/web/pool").value();
    assert(*service.pool() == pool && service.pool()->node().name() == "pool");
    assert(!document.find<as3::Pool>("/shop/web/service") && !document.find("/shop/none"));
    assert(!service.policy_waf() && !service.policy_waf().object());

    // A word, and then a block with one class of many.
    const auto monitors = pool.monitors().value();
    assert(monitors.size() == 2 && monitors[0].text() == "http" && !monitors[0].object());
    const auto health = monitors[1].object<as3::MonitorHttp>().value();
    assert(health.receive() == "ok");
    const as3::Monitor &base = health;
    assert(base == *monitors[1].object<as3::Monitor>());
    assert(health.node().parent()->is<as3::Application>());
    assert(!document.root<as3::Adc>().node().parent());
}

static void each_value_has_its_type(const Document &document) {
    const auto service = service_of(document);
    const auto addresses = service.virtual_addresses()->items();
    assert(addresses.size() == 2 && addresses[1].network()->prefix == 128);
    assert(service.virtual_port().integer() == 443);
    const auto pool = *service.pool();
    assert(pool.load_balancing_mode() == as3::PoolLoadBalancingMode::least_connections_member);
    assert(!pool.label() && pool.minimum_members_active() == 1);
    assert(!pool.node().has("minimumMembersActive") && pool.node().has("loadBalancingMode"));
    const auto controls = document.all<as3::Controls>().at(0);
    assert(controls.archive_timestamp() == model::Time(std::chrono::seconds(1798137000)));
}

static void a_link_to_the_device_finds_its_object(const Document &document) {
    const auto http = service_of(document).profile_http();
    assert(http.device()->path() == "/Common/http");
    assert(http.device()->kinds() == std::vector<std::string>{"ltm/profile/http"});
    bigip::ArchiveOptions options;
    options.format = "scf";
    bigip::Drivers drivers;
    drivers.add("backup",
                bigip::Driver::archive(bigip::transport::Connection::file("fixtures/checkout.scf"), options));
    const auto view = bigip::Adaptor::open(drivers).device("backup").load<model::ltm::Pool>();
    assert(code_of<bigip::error>([&] { (void) http.device()->find(view); }) == "bigip.view.not-loaded");
}

static void a_fault_is_an_error_at_the_read() {
    const auto document = onboarding::parse(read("do-faults.json"));
    assert(count_errors(document) == 2);
    const auto wrong = document.find<onboarding::Vlan>("/Common/wrong-type").value();
    const auto none = document.find<onboarding::Vlan>("/Common/no-value").value();
    assert(code_of<bigip::invalid_error>([&] { (void) wrong.tag(); }) == "bigip.document.type");
    assert(code_of<bigip::not_found_error>([&] { (void) none.tag(); }) == "bigip.document.no-object");
    assert(code_of<bigip::invalid_error>([] { (void) onboarding::parse("{\"passphrase\": \"hush"); }) != "no error");
}

static void a_block_gives_the_native_objects_that_it_sets() {
    const auto document = onboarding::parse(read("do.json"));
    assert(count_errors(document) == 0);
    const auto own = document.all<onboarding::SelfIp>().at(0);
    const model::net::Self address = own.object();
    assert(address.name() == "/Common/internal-self");
    const auto vlan = document.find<onboarding::Vlan>("/Common/internal").value();
    assert(vlan.tag() == 4094 && vlan.interfaces().at(0).name().device()->path() == "1.1");
    assert(*address.vlan() == vlan.object());
    assert(vlan.object().tag() == model::NumberOrWord(4094));
    const auto view = document.root<onboarding::Device>().view();
    assert(view.all<model::net::Vlan>().size() == 2);

    // The name of a community is a secret, so its object has another name.
    const auto faults = onboarding::parse(read("do-faults.json"));
    const auto community = faults.all<onboarding::SnmpCommunity>().at(0);
    assert(community.object().name() == "/Common/hidden-1");
    std::ostringstream shown;
    shown << community;
    assert(shown.str().find("hush") == std::string::npos);

    // A document that is only one object has no names for its native objects.
    const auto alone = onboarding::parse<onboarding::Vlan>("{\"class\": \"VLAN\", \"interfaces\": []}");
    assert(code_of<bigip::error>([&] { (void) alone.root<onboarding::Vlan>().object(); }) != "no error");
}

static void a_resource_is_an_object_of_its_native_kind() {
    const auto document = declarative::parse(read("declared.json"));
    const auto resources = document.all<declarative::Resource>();
    const auto server = resources.at(0).object().as<model::ltm::Virtual>().value();
    assert(server.default_pool()->name() == "/Store/shop/web");
    assert(code_of<bigip::error>([&] { (void) resources.at(1).object(); }) == "bigip.declared.kind");
}

static void a_document_can_be_one_object() {
    const auto document = as3::parse<as3::Monitor>("{\"class\": \"Monitor\", \"monitorType\": \"http\"}");
    assert(document.root<as3::MonitorHttp>() == document.root<as3::Monitor>());
    assert(document.root<as3::Monitor>().node().class_id() == "Monitor:http");
}

int main() {
    {
        const auto document = as3::parse(read("as3.json"));
        assert(count_errors(document) == 0 && document.engine() == "as3");
        a_service_leads_to_its_certificate_and_key(document);
        a_link_works_like_a_pointer(document);
        each_value_has_its_type(document);
        a_link_to_the_device_finds_its_object(document);
    }
    // An object keeps its document.
    const auto pool = as3::parse(read("as3.json")).all<as3::Pool>().at(0);
    assert(pool.node().name() == "pool");
    a_fault_is_an_error_at_the_read();
    a_block_gives_the_native_objects_that_it_sets();
    a_resource_is_an_object_of_its_native_kind();
    a_document_can_be_one_object();
    std::cout << "documents: passed\n";
}
