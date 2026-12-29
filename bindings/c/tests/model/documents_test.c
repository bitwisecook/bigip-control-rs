// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The documents of fixtures/documents, in the generated headers.

#include "archive.h"

#include "c/bigip/document/as3.h"
#include "c/bigip/document/declarative_api.h"
#include "c/bigip/document/fast.h"
#include "c/bigip/document/iapps.h"
#include "c/bigip/document/iapps_lx.h"
#include "c/bigip/document/onboarding.h"
#include "c/bigip/model/ltm.h"
#include "c/bigip/model/net.h"

#include <stdio.h>
#include <stdlib.h>

typedef bigip_result (*parse_function)(const char *, bigip_document **, bigip_error **);

static bigip_document *read_document(const char *name, parse_function parse) {
    char path[256];
    snprintf(path, sizeof path, "fixtures/documents/%s", name);
    FILE *file = fopen(path, "rb");
    assert(file);
    char *json = calloc(1 << 16, 1);
    assert(json && fread(json, 1, (1 << 16) - 1, file) > 0);
    fclose(file);
    bigip_document *document = NULL;
    bigip_error *error = NULL;
    assert(parse(json, &document, &error) == BIGIP_SUCCEEDED && !error);
    free(json);
    return document;
}

static bool same(const char *text, const char *other) {
    return text && strcmp(text, other) == 0;
}

static size_t count_errors(const bigip_document *document) {
    size_t count = 0;
    for (size_t i = 0; i < bigip_document_finding_count(document); i++) {
        const bigip_document_finding *finding = bigip_document_finding_at(document, i);
        assert(!strstr(finding->text, "hush") && !strstr(finding->path, "hush"));
        count += finding->is_error;
    }
    return count;
}

static void test_a_service_leads_to_its_certificate_and_key(const bigip_document *document) {
    bigip_error *error = NULL;
    bigip_as3_service_https service;
    bigip_as3_tls_server tls;
    bigip_as3_tls_server_certificates entry;
    bigip_as3_certificate certificate;
    const bigip_document_value *value = NULL;
    size_t at = 0;
    assert(bigip_as3_service_https_next(document, &at, &service) == BIGIP_GOT_VALUE);
    assert(bigip_as3_service_https_get_server_tls(service, &tls, &error) == BIGIP_GOT_VALUE);
    at = 0;
    assert(bigip_as3_tls_server_next_certificates(tls, &at, &entry, &error) == BIGIP_GOT_VALUE);
    assert(bigip_as3_tls_server_certificates_get_certificate(entry, &certificate, &error) == BIGIP_GOT_VALUE);
    assert(bigip_as3_certificate_get_certificate(certificate, &value, &error) == BIGIP_GOT_VALUE);
    assert(same(value->text, "fixture certificate"));
    assert(bigip_as3_certificate_get_private_key(certificate, &value, &error) == BIGIP_GOT_VALUE);
    assert(same(value->text, "fixture-hush-key"));
    assert(certificate.object.block->user_count == 1);
    assert(same(certificate.object.block->users[0].path, "/shop/web/tls/certificates/0/certificate"));
    bigip_document_object user;
    size_t next = 0;
    assert(bigip_document_object_next_user(certificate.object, &next, &user) == BIGIP_GOT_VALUE);
    assert(user.block == entry.object.block);
    assert(bigip_document_object_next_user(certificate.object, &next, &user) == BIGIP_GOT_EMPTY);
    assert(bigip_as3_tls_server_next_certificates(tls, &at, &entry, &error) == BIGIP_GOT_EMPTY);
}

static void test_a_link_gives_the_block_and_a_list_gives_its_items(const bigip_document *document) {
    bigip_error *error = NULL;
    bigip_as3_tenant tenant;
    bigip_as3_application application;
    bigip_as3_service_https service;
    bigip_as3_pool pool, linked;
    size_t at = 0;
    const bigip_document_object root = {document, bigip_document_block(document, "")};
    assert(bigip_as3_tenant_find_in(root, "shop", &tenant) == BIGIP_GOT_VALUE);
    assert(bigip_as3_application_next_in(tenant.object, &at, &application) == BIGIP_GOT_VALUE);
    assert(bigip_as3_pool_find_in(application.object, "pool", &pool) == BIGIP_GOT_VALUE);
    assert(bigip_as3_pool_find_in(application.object, "service", &pool) == BIGIP_GOT_EMPTY);
    assert(bigip_as3_service_https_find_in(application.object, "service", &service) == BIGIP_GOT_VALUE);
    assert(bigip_as3_service_https_get_pool(service, &linked, &error) == BIGIP_GOT_VALUE);
    assert(linked.object.block == pool.object.block);
    assert(same(bigip_document_object_path(pool.object), "/shop/web/pool"));

    // A word, and then a block with one class of many.
    const bigip_document_value *value = NULL;
    bigip_as3_monitor_http health;
    bigip_document_object any;
    const char *text = NULL;
    at = 0;
    assert(bigip_as3_pool_next_monitors(pool, &at, &value, &error) == BIGIP_GOT_VALUE);
    assert(same(value->text, "http") && !bigip_document_object_of(document, value, &any));
    assert(bigip_as3_pool_next_monitors(pool, &at, &value, &error) == BIGIP_GOT_VALUE);
    assert(bigip_document_object_of(document, value, &any));
    assert(bigip_as3_monitor_http_of(any, &health));
    assert(bigip_as3_pool_next_monitors(pool, &at, &value, &error) == BIGIP_GOT_EMPTY);
    assert(bigip_as3_monitor_http_get_receive(health, &text, &error) == BIGIP_GOT_VALUE && same(text, "ok"));
    assert(bigip_as3_monitor_http_base(health).object.block == any.block);
    assert(bigip_document_object_parent(health.object, &any) && any.block == application.object.block);
    assert(!bigip_document_object_parent(root, &any));
}

static void test_each_value_has_its_type(const bigip_document *document) {
    bigip_error *error = NULL;
    bigip_as3_service_https service;
    bigip_as3_pool pool;
    bigip_as3_controls controls;
    const bigip_document_value *value = NULL;
    size_t at = 0;
    assert(bigip_as3_service_https_next(document, &at, &service) == BIGIP_GOT_VALUE);
    assert(bigip_as3_service_https_get_virtual_addresses(service, &value, &error) == BIGIP_GOT_VALUE);
    assert(value->type == BIGIP_DOCUMENT_LIST && value->count == 2);
    assert(value->items[1].type == BIGIP_DOCUMENT_ADDRESS && value->items[1].network->prefix == 128);
    assert(bigip_as3_service_https_get_virtual_port(service, &value, &error) == BIGIP_GOT_VALUE);
    assert(value->type == BIGIP_DOCUMENT_INTEGER && value->integer == 443);

    at = 0;
    bigip_as3_pool_load_balancing_mode mode;
    int64_t minimum = 0;
    const char *label = NULL;
    assert(bigip_as3_pool_next(document, &at, &pool) == BIGIP_GOT_VALUE);
    assert(bigip_as3_pool_get_load_balancing_mode(pool, &mode, &error) == BIGIP_GOT_VALUE);
    assert(mode == BIGIP_AS3_POOL_LOAD_BALANCING_MODE_LEAST_CONNECTIONS_MEMBER);
    assert(bigip_as3_pool_get_label(pool, &label, &error) == BIGIP_GOT_EMPTY && !error);
    assert(bigip_block_value(pool.object.block, "minimumMembersActive"));
    assert(bigip_as3_pool_get_minimum_members_active(pool, &minimum, &error) == BIGIP_GOT_VALUE && minimum == 1);
    assert(!bigip_document_object_has(pool.object, "minimumMembersActive"));
    assert(bigip_document_object_has(pool.object, "loadBalancingMode"));

    at = 0;
    time_t time = 0;
    assert(bigip_as3_controls_next(document, &at, &controls) == BIGIP_GOT_VALUE);
    assert(bigip_as3_controls_get_archive_timestamp(controls, &time, &error) == BIGIP_GOT_VALUE);
    assert(time == 1798137000);
}

static void test_a_link_to_the_device_finds_its_object(const bigip_document *document) {
    bigip_error *error = NULL;
    bigip_as3_service_https service;
    const bigip_document_value *value = NULL;
    size_t at = 0;
    assert(bigip_as3_service_https_next(document, &at, &service) == BIGIP_GOT_VALUE);
    assert(bigip_as3_service_https_get_profile_http(service, &value, &error) == BIGIP_GOT_VALUE);
    assert(value->type == BIGIP_DOCUMENT_DEVICE && same(value->text, "/Common/http"));
    assert(value->count == 1 && same(value->names[0], "ltm/profile/http"));

    bigip_device *device = open_backup("fixtures/checkout.scf", "scf");
    static const char *const kinds[] = {BIGIP_LTM_POOL_KIND};
    const bigip_load_options options = {.kinds = kinds, .kind_count = 1};
    bigip_view *view = NULL;
    assert(bigip_device_load(device, &options, &view, &error) == BIGIP_SUCCEEDED);
    bigip_ltm_pool pool;
    at = 0;
    assert(bigip_ltm_pool_next(view, &at, &pool, &error) == BIGIP_GOT_VALUE);
    const char *name = bigip_object_name(pool.object);
    const bigip_key *key = NULL;
    assert(bigip_view_named(view, kinds, 1, name, &key, &error) == BIGIP_SUCCEEDED);
    assert(bigip_view_get(view, key) == pool.object.observation);
    assert(bigip_view_named(view, kinds, 1, "/Common/none", &key, &error) == BIGIP_FAILED && !key);
    assert(failed_with(error, "bigip.view.not-loaded"));
    bigip_object found;
    assert(bigip_document_find(value, view, &found, &error) == BIGIP_GOT_FAILED);
    assert(failed_with(error, "bigip.view.not-loaded"));
    bigip_view_free(view);

    // A load of a name shows that the device does not have the object.
    bigip_key *none = NULL;
    assert(bigip_key_new(BIGIP_LTM_POOL_KIND, "/Common/none", &none, &error) == BIGIP_SUCCEEDED);
    const bigip_load_options one = {.keys = (const bigip_key *const *) &none, .key_count = 1};
    assert(bigip_device_load(device, &one, &view, &error) == BIGIP_SUCCEEDED);
    assert(bigip_view_named(view, kinds, 1, "/Common/none", &key, &error) == BIGIP_FAILED);
    assert(failed_with(error, "bigip.view.not-found"));
    bigip_key_free(none);
    bigip_view_free(view);
    bigip_device_free(device);
}

static void test_a_fault_is_an_error_at_the_read(void) {
    bigip_error *error = NULL;
    bigip_document *document = read_document("do-faults.json", bigip_onboarding_parse);
    assert(count_errors(document) == 2);
    bigip_onboarding_vlan wrong, none;
    bigip_onboarding_self_ip own;
    const bigip_document_object common = {document, bigip_document_block(document, "/Common")};
    int64_t tag = 0;
    assert(bigip_onboarding_vlan_find_in(common, "wrong-type", &wrong) == BIGIP_GOT_VALUE);
    assert(bigip_onboarding_vlan_get_tag(wrong, &tag, &error) == BIGIP_GOT_FAILED);
    assert(!strstr(bigip_error_message(error), "hush") && failed_with(error, "bigip.document.type"));
    assert(bigip_onboarding_vlan_find_in(common, "no-value", &none) == BIGIP_GOT_VALUE);
    assert(bigip_onboarding_vlan_get_tag(none, &tag, &error) == BIGIP_GOT_FAILED);
    assert(same(bigip_error_class(error), "not-found") && failed_with(error, "bigip.document.no-object"));
    assert(bigip_onboarding_self_ip_find_in(common, "no-vlan", &own) == BIGIP_GOT_VALUE);
    bigip_document_object vlan;
    assert(bigip_onboarding_self_ip_get_vlan(own, &vlan, &error) == BIGIP_GOT_FAILED);
    assert(failed_with(error, "bigip.document.missing"));
    const bigip_block *later = bigip_document_block(document, "/Common/later-class");
    assert(later && !later->class_id);
    char *json = NULL;
    assert(bigip_document_json(document, later->path, &json, &error) == BIGIP_SUCCEEDED);
    assert(strstr(json, "\"size\":5"));
    bigip_text_free(json);
    for (size_t i = 0; i < bigip_document_block_count(document); i++) {
        assert(!strstr(bigip_document_block_at(document, i)->shown, "hush"));
    }
    bigip_document_free(document);

    assert(bigip_onboarding_parse("{\"passphrase\": \"hush", &document, &error) == BIGIP_FAILED && !document);
    assert(!strstr(bigip_error_message(error), "hush"));
    bigip_error_free(error);
}

static void test_a_number_can_be_a_text_or_a_pointer(void) {
    bigip_error *error = NULL;
    bigip_document *document = read_document("do.json", bigip_onboarding_parse);
    assert(count_errors(document) == 0);
    const bigip_document_object common = {document, bigip_document_block(document, "/Common")};
    bigip_onboarding_vlan vlan;
    int64_t tag = 0;
    assert(bigip_onboarding_vlan_find_in(common, "internal", &vlan) == BIGIP_GOT_VALUE);
    assert(bigip_onboarding_vlan_get_tag(vlan, &tag, &error) == BIGIP_GOT_VALUE && tag == 4094);
    bigip_document_free(document);
}

static void test_a_resource_is_an_object_of_its_native_kind(void) {
    bigip_error *error = NULL;
    bigip_document *document = read_document("declared.json", bigip_declarative_api_parse);
    bigip_declarative_api_resource resource;
    bigip_object object;
    bigip_ltm_virtual server;
    bigip_ltm_pool pool;
    size_t at = 0;
    assert(bigip_declarative_api_resource_next(document, &at, &resource) == BIGIP_GOT_VALUE);
    assert(bigip_declarative_api_resource_native(resource, &object, &error) == BIGIP_GOT_VALUE);
    assert(bigip_ltm_virtual_of(object, &server));
    assert(bigip_ltm_virtual_get_default_pool(server, &pool, &error) == BIGIP_GOT_VALUE);
    assert(same(bigip_object_name(pool.object), "/Store/shop/web"));
    assert(bigip_declarative_api_resource_next(document, &at, &resource) == BIGIP_GOT_VALUE);
    assert(bigip_declarative_api_resource_native(resource, &object, &error) == BIGIP_GOT_FAILED);
    assert(failed_with(error, "bigip.declared.kind"));
    bigip_document_free(document);
}

static void test_a_block_gives_the_native_objects_that_it_sets(void) {
    bigip_error *error = NULL;
    bigip_document *document = read_document("do.json", bigip_onboarding_parse);
    const bigip_document_object common = {document, bigip_document_block(document, "/Common")};
    bigip_onboarding_self_ip own;
    bigip_object object;
    bigip_net_self address;
    bigip_net_vlan vlan;
    bigip_number_or_word tag;
    assert(bigip_onboarding_self_ip_find_in(common, "internal-self", &own) == BIGIP_GOT_VALUE);
    assert(bigip_onboarding_self_ip_native(own, &object, &error) == BIGIP_GOT_VALUE);
    assert(bigip_net_self_of(object, &address));
    assert(bigip_net_self_get_vlan(address, &object, &error) == BIGIP_GOT_VALUE);
    assert(bigip_net_vlan_of(object, &vlan));
    assert(bigip_net_vlan_get_tag(vlan, &tag, &error) == BIGIP_GOT_VALUE && tag.number == 4094);
    bigip_document_free(document);

    // The name of a community is a secret, so its object has another name.
    size_t at = 0;
    bigip_onboarding_snmp_community community;
    document = read_document("do-faults.json", bigip_onboarding_parse);
    assert(bigip_onboarding_snmp_community_next(document, &at, &community) == BIGIP_GOT_VALUE);
    assert(bigip_onboarding_snmp_community_native(community, &object, &error) == BIGIP_GOT_VALUE);
    assert(same(bigip_object_name(object), "/Common/hidden-1"));
    bigip_document_free(document);
}

static void test_a_document_can_be_one_object(void) {
    bigip_document *document = NULL;
    bigip_error *error = NULL;
    bigip_as3_monitor_http monitor;
    const char json[] = "{\"class\": \"Monitor\", \"monitorType\": \"http\"}";
    assert(bigip_document_parse("as3", BIGIP_AS3_MONITOR_CLASS, json, &document, &error) == BIGIP_SUCCEEDED);
    const bigip_document_object root = {document, bigip_document_block(document, "")};
    assert(bigip_as3_monitor_http_of(root, &monitor));
    bigip_document_free(document);
    assert(bigip_document_parse("as3", "Pol", json, &document, &error) == BIGIP_FAILED);
    assert(failed_with(error, "bigip.c.argument"));
    assert(bigip_document_parse("other", NULL, json, &document, &error) == BIGIP_FAILED);
    assert(failed_with(error, "bigip.c.argument"));
}

int main(void) {
    bigip_document *document = read_document("as3.json", bigip_as3_parse);
    assert(count_errors(document) == 0 && same(bigip_document_engine(document), "as3"));
    test_a_service_leads_to_its_certificate_and_key(document);
    test_a_link_gives_the_block_and_a_list_gives_its_items(document);
    test_each_value_has_its_type(document);
    test_a_link_to_the_device_finds_its_object(document);
    bigip_document_free(document);
    test_a_fault_is_an_error_at_the_read();
    test_a_number_can_be_a_text_or_a_pointer();
    test_a_resource_is_an_object_of_its_native_kind();
    test_a_block_gives_the_native_objects_that_it_sets();
    test_a_document_can_be_one_object();
    puts("documents: passed");
    return 0;
}
