// SPDX-License-Identifier: MIT

// Create an HTTPS virtual server, change it and remove it.
//
// The program uses a simulated device, so it needs no address and no password. It changes only the
// objects that it creates.

#include "../connect.h"
#include "c/bigip/model/ltm.h"

static const char *const pool_name = "/Common/shop";
static const char *const web_server = "/Common/192.0.2.21:8080";
static const char *const tls_name = "/Common/shop-tls";
static const char *const listener_name = "/Common/shop-https";

// The keys of the three objects.
typedef struct {
    bigip_key *pool;
    bigip_key *tls;
    bigip_key *listener;
} shop_keys;

static bigip_transaction *begin(const bigip_device *device, const char *request) {
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    check(bigip_device_transaction(device, request, &tx, &error), &error);
    return tx;
}

static void commit(bigip_transaction *tx) {
    bigip_outcome *outcome = NULL;
    bigip_error *error = NULL;
    check(bigip_transaction_commit(tx, NULL, &outcome, &error), &error);
    if (!bigip_outcome_committed(outcome)) stop("The device did not commit the change");
    bigip_outcome_free(outcome);
    bigip_transaction_free(tx);
}

// Adds a part of an object, such as a member of a pool.
static void add_part(bigip_transaction *tx, const bigip_key *owner, const char *kind, const char *name,
                     const bigip_field_value *fields, size_t count) {
    bigip_key *part = NULL;
    bigip_error *error = NULL;
    check(bigip_key_part(owner, kind, name, &part, &error), &error);
    check(bigip_transaction_add(tx, part, fields, count, &error), &error);
    bigip_key_free(part);
}

static void create(const bigip_device *device, const shop_keys *keys) {
    bigip_error *error = NULL;
    // Put all the objects in one transaction. The device creates all of them, or none.
    bigip_transaction *tx = begin(device, "shop-create");

    // The pool sends the traffic to one web server.
    const bigip_field_value mode[] = {
        {.name = "load-balancing-mode", .value = {.type = BIGIP_DATA_TEXT, .text = "round-robin"}},
    };
    check(bigip_transaction_add(tx, keys->pool, mode, 1, &error), &error);
    const bigip_field_value member[] = {
        {.name = "address", .value = {.type = BIGIP_DATA_TEXT, .text = "192.0.2.21"}},
        {.name = "ratio", .value = {.type = BIGIP_DATA_INTEGER, .integer = 1}},
    };
    add_part(tx, keys->pool, "ltm/pool/members", web_server, member, 2);

    // The client SSL profile has the site name that a browser asks for.
    // It uses the certificate and key of its parent profile, which each device has.
    const bigip_field_value site[] = {
        {.name = "server-name", .value = {.type = BIGIP_DATA_TEXT, .text = "shop.example.test"}},
    };
    check(bigip_transaction_add(tx, keys->tls, site, 1, &error), &error);

    // The virtual server receives the HTTPS traffic and sends it to the pool.
    const bigip_field_value listener[] = {
        {.name = "destination", .value = {.type = BIGIP_DATA_TEXT, .text = "/Common/192.0.2.10:443"}},
        {.name = "ip-protocol", .value = {.type = BIGIP_DATA_TEXT, .text = "tcp"}},
        {.name = "default-pool", .value = {.type = BIGIP_DATA_TEXT, .text = pool_name}},
    };
    check(bigip_transaction_add(tx, keys->listener, listener, 3, &error), &error);
    // The profile is for the connections from the clients.
    const bigip_field_value side[] = {
        {.name = "context", .value = {.type = BIGIP_DATA_TEXT, .text = "clientside"}},
    };
    add_part(tx, keys->listener, "ltm/virtual/profiles", tls_name, side, 1);

    // Read the device, then make sure that nothing blocks the change. The preview writes nothing.
    bigip_preview *preview = NULL;
    check(bigip_transaction_load(tx, NULL, &error), &error);
    check(bigip_transaction_preview(tx, &preview, &error), &error);
    if (!bigip_preview_ready(preview)) stop("The change is not ready");
    bigip_preview_free(preview);
    // Write the change.
    commit(tx);
}

static void show(const bigip_device *device) {
    bigip_error *error = NULL;
    // Read the virtual servers again, and follow the link to the pool.
    static const char *const kinds[] = {BIGIP_LTM_VIRTUAL_KIND};
    static const char *const follow[] = {"default-pool"};
    const bigip_load_options options = {.kinds = kinds, .kind_count = 1, .follow = follow, .follow_count = 1};
    bigip_view *view = NULL;
    check(bigip_device_load(device, &options, &view, &error), &error);
    bigip_ltm_virtual listener;
    bigip_ltm_pool pool;
    const bigip_endpoint *destination = NULL;
    if (!got(bigip_ltm_virtual_find(view, listener_name, &listener, &error), &error) ||
        !got(bigip_ltm_virtual_get_destination(listener, &destination, &error), &error) ||
        !got(bigip_ltm_virtual_get_default_pool(listener, &pool, &error), &error)) {
        stop("The virtual server is not complete");
    }

    // Read the client SSL profile.
    bigip_view *profiles = load(device, BIGIP_LTM_PROFILE_CLIENT_SSL_KIND, &tls_name, 1);
    bigip_ltm_profile_client_ssl tls;
    const char *site = NULL;
    if (!got(bigip_ltm_profile_client_ssl_find(profiles, tls_name, &tls, &error), &error) ||
        !got(bigip_ltm_profile_client_ssl_get_server_name(tls, &site, &error), &error)) {
        stop("The profile is not complete");
    }

    // Each line has the address, the site name, and the web server with its ratio.
    bigip_ltm_pool_member member;
    for (size_t i = 0; got(bigip_ltm_pool_next_members(pool, &i, &member, &error), &error);) {
        int64_t ratio = 0;
        if (!got(bigip_ltm_pool_member_get_ratio(member, &ratio, &error), &error)) stop("The member has no ratio");
        printf("%s:%u %s -> %s ratio %lld\n", destination->address, (unsigned)destination->port, site,
               bigip_object_name(member.object), (long long)ratio);
    }
    bigip_view_free(profiles);
    bigip_view_free(view);
}

static void change(const bigip_device *device, const shop_keys *keys) {
    bigip_error *error = NULL;
    // Change the site name of the profile and the ratio of the member, in one transaction.
    bigip_transaction *tx = begin(device, "shop-change");
    bigip_ltm_profile_client_ssl_edit tls;
    bigip_ltm_pool_edit pool;
    if (!bigip_ltm_profile_client_ssl_edit_of(tx, keys->tls, &tls) || !bigip_ltm_pool_edit_of(tx, keys->pool, &pool)) {
        stop("The keys have other kinds");
    }
    check(bigip_ltm_profile_client_ssl_set_server_name(tls, "store.example.test", &error), &error);
    check(bigip_ltm_pool_member_set_ratio(bigip_ltm_pool_edit_members(pool, web_server), 3, &error), &error);
    commit(tx);
}

static void remove_all(const bigip_device *device, const shop_keys *keys) {
    bigip_error *error = NULL;
    // Delete the virtual server first, because it uses the profile and the pool.
    bigip_transaction *tx = begin(device, "shop-remove");
    check(bigip_transaction_delete(tx, keys->listener, &error), &error);
    check(bigip_transaction_delete(tx, keys->tls, &error), &error);
    check(bigip_transaction_delete(tx, keys->pool, &error), &error);
    commit(tx);
}

static void print_names(const bigip_device *device, const char *kind) {
    bigip_keys *names = NULL;
    bigip_error *error = NULL;
    check(bigip_device_names(device, kind, NULL, &names, &error), &error);
    for (size_t i = 0; i < bigip_keys_count(names); ++i) printf(" %s", bigip_key_name(bigip_keys_at(names, i)));
    bigip_keys_free(names);
}

int main(void) {
    // The simulated device has one pool, which belongs to another application.
    const bigip_fixture_member other = {"/Common/web9:80", 1};
    bigip_fixture_device *simulator = NULL;
    bigip_connection *connection = NULL;
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    check(bigip_fixture_device_pool("/Common/other", &other, 1, &simulator, &error), &error);
    check(bigip_connection_fixture(simulator, &connection, &error), &error);
    check(bigip_driver_rest(connection, &driver, &error), &error);
    bigip_connection_free(connection);
    bigip_device *device = open_device(driver);

    shop_keys keys = {0};
    check(bigip_device_key(device, BIGIP_LTM_POOL_KIND, pool_name, &keys.pool, &error), &error);
    check(bigip_device_key(device, BIGIP_LTM_PROFILE_CLIENT_SSL_KIND, tls_name, &keys.tls, &error), &error);
    check(bigip_device_key(device, BIGIP_LTM_VIRTUAL_KIND, listener_name, &keys.listener, &error), &error);

    create(device, &keys);
    show(device);
    change(device, &keys);
    show(device);
    remove_all(device, &keys);
    // Read the names again. Only the pool of the other application stays.
    printf("After the removal:");
    print_names(device, BIGIP_LTM_VIRTUAL_KIND);
    print_names(device, BIGIP_LTM_POOL_KIND);
    putchar('\n');

    bigip_key_free(keys.listener);
    bigip_key_free(keys.tls);
    bigip_key_free(keys.pool);
    bigip_device_free(device);
    bigip_fixture_device_free(simulator);
    return EXIT_SUCCESS;
}
