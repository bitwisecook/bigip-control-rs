// SPDX-License-Identifier: MIT

#include "../../bigip.h"

#undef NDEBUG
#include <assert.h>
#include <string.h>

static const char SECRET[] = "sentinel-hunter2";
static const char MAP[] =
    "[sources.vault-prod]\n"
    "kind = \"vault\"\n"
    "address = \"https://vault.shop.example:8200\"\n"
    "role = \"bigip-west\"\n"
    "allow = [{ application = \"checkout\", locations = [\"kv/shop/*\"] }]\n"
    "[secrets.checkout-probe]\n"
    "source = \"vault-prod\"\n"
    "secret = \"kv/shop/probe#password\"\n"
    "version = \"3\"\n";
static const bigip_secret_token PROBE = {"checkout-probe", NULL, NULL};

typedef struct {
    const char *value; // NULL makes the resolver fail
    bool absent; // the store does not have the secret
    int calls;
    int releases;
} store;

static void release_store(void *context) {
    ++((store *)context)->releases;
}

static bool read_store(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    store *vault = context;
    ++vault->calls;
    assert(strcmp(lookup->source, "vault-prod") == 0 && strcmp(lookup->kind, "vault") == 0);
    assert(strcmp(lookup->location, "kv/shop/probe#password") == 0 && strcmp(lookup->version, "3") == 0);
    assert(strcmp(lookup->application, "checkout") == 0 && lookup->setting_count == 2);
    assert(strcmp(lookup->settings[0].name, "address") == 0);
    assert(strcmp(bigip_secret_lookup_setting(lookup, "role"), "bigip-west") == 0);
    if (vault->absent) return true;
    return vault->value && bigip_secret_answer_set(answer, vault->value, strlen(vault->value));
}

// Accepts each token, and gives its location as the value.
static bool echo(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    (void)context;
    assert(*lookup->kind == '\0' && *lookup->application == '\0' && lookup->setting_count == 0);
    return bigip_secret_answer_set(answer, lookup->location, strlen(lookup->location));
}

static void check_reason(const void *result, bigip_secret_reason reason, char *error,
                         bigip_secret_reason expected, const char *name) {
    assert(!result && reason == expected && strcmp(bigip_secret_reason_name(reason), name) == 0);
    assert(error && !strstr(error, SECRET));
    bigip_parse_error_free(error);
}

static void refuses(const bigip_secret_agent *agent, const char *application, bigip_secret_token token,
                    bigip_secret_reason expected, const char *name) {
    bigip_secret_reason reason = BIGIP_SECRET_OK;
    char *error = NULL;
    const void *value = bigip_secret_agent_get(agent, application, &token, &reason, &error);
    check_reason(value, reason, error, expected, name);
    assert(!bigip_secret_agent_check(agent, application, &token, NULL, NULL));
}

static void gives(const bigip_secret_resolver *resolver, bigip_secret_token token, const char *expected) {
    bigip_secret_reason reason = BIGIP_SECRET_NOT_FOUND;
    char *error = NULL;
    const bigip_secret_value *value = bigip_secret_resolver_get(resolver, &token, &reason, &error);
    assert(value && reason == BIGIP_SECRET_OK && !error);
    const bigip_bytes bytes = bigip_secret_value_bytes(value);
    assert(bytes.length == strlen(expected) && memcmp(bytes.data, expected, bytes.length) == 0);
    bigip_secret_value_free(value);
}

static void fails(const bigip_secret_resolver *resolver, bigip_secret_token token,
                  bigip_secret_reason expected, const char *name) {
    bigip_secret_reason reason = BIGIP_SECRET_OK;
    char *error = NULL;
    const void *value = bigip_secret_resolver_get(resolver, &token, &reason, &error);
    check_reason(value, reason, error, expected, name);
}

// test_resolvers.py has the cases of the built-in resolvers.
static void check_resolvers(void) {
    const bigip_secret_token version = {"checkout-probe", NULL, "2"}, path = {"kv/shop/api#key", "any", NULL};
    char *error = NULL;
    const bigip_secret_resolver *last = bigip_secret_resolver_new(echo, NULL, NULL, &error);
    const char *given[] = {"--secret=after=ignored", "--secret", "checkout-probe=sentinel-hunter2"};
    const bigip_secret_resolver *arguments =
        bigip_secret_resolver_arguments(3, (char *const *)given, &error);
    const bigip_secret_resolver *missing = bigip_secret_resolver_key_value("absent.properties", &error);
    assert(last && arguments && missing && !error);
    gives(last, path, "kv/shop/api#key");
    gives(arguments, PROBE, SECRET);
    fails(arguments, (bigip_secret_token){"after", NULL, NULL}, BIGIP_SECRET_NOT_FOUND, "not_found");
    fails(arguments, version, BIGIP_SECRET_RESOLVER_FAILED, "resolver_failed");
    fails(missing, PROBE, BIGIP_SECRET_RESOLVER_FAILED, "resolver_failed");
    fails(last, (bigip_secret_token){"sentinel-hunter2!", NULL, NULL}, BIGIP_SECRET_INVALID_TOKEN, "invalid_token");
    fails(NULL, PROBE, BIGIP_SECRET_INVALID_ARGUMENT, "invalid_argument");

    const bigip_secret_resolver *found[] = {arguments, last}, *broken[] = {missing, last};
    const bigip_secret_resolver *chain = bigip_secret_resolver_chain(found, 2, &error);
    const bigip_secret_resolver *stops = bigip_secret_resolver_chain(broken, 2, &error);
    const bigip_secret_resolver *empty = bigip_secret_resolver_chain(NULL, 0, &error);
    assert(chain && stops && empty && !error);
    bigip_secret_resolver_free(last); // a chain shares its resolvers
    bigip_secret_resolver_free(arguments);
    bigip_secret_resolver_free(missing);
    gives(chain, PROBE, SECRET);
    gives(chain, path, "kv/shop/api#key");
    fails(stops, PROBE, BIGIP_SECRET_RESOLVER_FAILED, "resolver_failed");
    fails(empty, PROBE, BIGIP_SECRET_NOT_FOUND, "not_found");

    // A direct request has the cause of a failure.
    bigip_secret_reason reason = BIGIP_SECRET_OK;
    const bigip_secret_lookup lookup = {.location = "checkout-probe", .version = "2"};
    assert(!bigip_secret_resolver_resolve(chain, &lookup, &reason, &error));
    assert(reason == BIGIP_SECRET_RESOLVER_FAILED && strcmp(error, "this resolver has no versions") == 0);
    bigip_parse_error_free(error);
    assert(!bigip_secret_resolver_resolve(chain, NULL, &reason, NULL) && reason == BIGIP_SECRET_INVALID_ARGUMENT);
    const bigip_secret_lookup nowhere = {0};
    assert(!bigip_secret_resolver_resolve(chain, &nowhere, &reason, NULL) && reason == BIGIP_SECRET_INVALID_ARGUMENT);

    const char *incorrect[] = {"program", "--secret", "sentinel-hunter2"};
    assert(!bigip_secret_resolver_arguments(3, (char *const *)incorrect, &error) && !strstr(error, SECRET));
    bigip_parse_error_free(error);
    assert(!bigip_secret_resolver_arguments(-1, NULL, NULL) && !bigip_secret_resolver_arguments(1, NULL, NULL));
    const bigip_secret_resolver *hole[] = {NULL};
    assert(!bigip_secret_resolver_chain(hole, 1, NULL) && !bigip_secret_resolver_chain(NULL, 1, NULL));
    assert(!bigip_secret_resolver_key_value(NULL, NULL) && !bigip_secret_resolver_dotenv(NULL, NULL, NULL));
    assert(!bigip_secret_resolver_env("\xff", NULL));
    bigip_secret_resolver_free(chain);
    bigip_secret_resolver_free(stops);
    bigip_secret_resolver_free(empty);
    bigip_secret_resolver_free(NULL);
}

// bindings/tests/test_write_secret.py has a device that gets the secret.
static void check_writer(const bigip_secret_resolver *resolver, const store *vault) {
    const bigip_ssh_options ssh = {"127.0.0.1", "writer", "fixture", "absent", 1};
    const bigip_rest_options rest = {"127.0.0.1", "writer", "fixture", 1, true};
    const bigip_secret_field password = {"ltm monitor http", "/Common/probe", "password"};
    const bigip_secret_field description = {"ltm monitor http", "/Common/probe", "description"};
    char *error = NULL;
    assert(!bigip_writer_open_rest(&rest, resolver, &error) && error && !strstr(error, "fixture"));
    bigip_parse_error_free(error);
    assert(!bigip_writer_open_rest(NULL, resolver, NULL) && !bigip_writer_open_ssh(NULL, resolver, NULL));
    const bigip_writer *writer = bigip_writer_open_ssh(&ssh, resolver, &error);
    assert(writer && !error);
    const int calls = vault->calls;
    bigip_secret_reason reason = BIGIP_SECRET_OK;
    // The read before the write fails, so the writer does not get the value.
    assert(!bigip_write_secret(writer, &password, &PROBE, &reason, &error));
    check_reason(NULL, reason, error, BIGIP_SECRET_NOT_WRITTEN, "not_written");
    assert(!bigip_write_secret(writer, &description, &PROBE, &reason, &error));
    check_reason(NULL, reason, error, BIGIP_SECRET_INVALID_ARGUMENT, "invalid_argument");
    const bigip_secret_token incorrect = {"sentinel-hunter2!", NULL, NULL};
    assert(!bigip_write_secret(writer, &password, &incorrect, &reason, &error));
    check_reason(NULL, reason, error, BIGIP_SECRET_INVALID_TOKEN, "invalid_token");
    assert(!bigip_write_secret(NULL, &password, &PROBE, NULL, NULL));
    assert(!bigip_write_secret(writer, NULL, &PROBE, NULL, NULL));
    assert(!bigip_write_secret(writer, &password, NULL, NULL, NULL));
    assert(vault->calls == calls);
    bigip_writer_free(writer);
    bigip_writer_free(NULL);
}

static void check_map(const bigip_secret_map *map) {
    bigip_secret_map_source source;
    assert(bigip_secret_map_source_at(map, 0, &source) && !bigip_secret_map_source_at(map, 1, &source));
    assert(strcmp(source.name, "vault-prod") == 0 && strcmp(source.kind, "vault") == 0);
    assert(strcmp(bigip_secret_map_name_at(map, 0), "checkout-probe") == 0 && !bigip_secret_map_name_at(map, 1));
    assert(strstr(bigip_secret_map_json(map), "\"kv/shop/*\""));

    const bigip_secret_token direct = {"kv/shop/other", "vault-prod", NULL};
    bigip_secret_reason reason = BIGIP_SECRET_NOT_ALLOWED;
    char *error = NULL;
    const bigip_secret_lookup *lookup = bigip_secret_map_lookup(map, "checkout", &direct, &reason, &error);
    assert(lookup && reason == BIGIP_SECRET_OK && !error);
    assert(strcmp(lookup->location, "kv/shop/other") == 0 && !lookup->version);
    assert(!bigip_secret_lookup_setting(lookup, "kind") && !bigip_secret_lookup_setting(lookup, NULL));
    bigip_secret_lookup_free(lookup);
    assert(!bigip_secret_map_lookup(map, "bank", &direct, &reason, NULL) && reason == BIGIP_SECRET_NOT_ALLOWED);

    const char *incorrect[] = {"token = sentinel-hunter2", "[sources.a]\npassword = \"sentinel-hunter2\"", NULL};
    for (size_t i = 0; i < 3; ++i) {
        assert(!bigip_secret_map_parse(incorrect[i], &error) && error && !strstr(error, SECRET));
        bigip_parse_error_free(error);
    }
}

int main(void) {
    char *error = NULL;
    const bigip_secret_map *map = bigip_secret_map_parse(MAP, &error);
    assert(map && !error);
    check_map(map);

    check_resolvers();

    store vault = {SECRET, false, 0, 0};
    assert(!bigip_secret_resolver_new(NULL, &vault, release_store, NULL) && vault.releases == 0);
    const bigip_secret_resolver *resolver = bigip_secret_resolver_new(read_store, &vault, release_store, &error);
    const bigip_secret_agent_resolver entry = {"vault", resolver}, incorrect = {"vault", NULL};
    const bigip_secret_agent *agent = bigip_secret_agent_new(map, &entry, 1, &error);
    const bigip_secret_agent *empty = bigip_secret_agent_new(map, NULL, 0, NULL);
    assert(agent && empty && !bigip_secret_agent_new(map, &incorrect, 1, NULL));
    bigip_secret_resolver_free(resolver); // an agent shares its resolvers
    bigip_secret_map_free(map); // and has its own map

    bigip_secret_reason reason = BIGIP_SECRET_NOT_ALLOWED;
    const bigip_secret_value *value = bigip_secret_agent_get(agent, "checkout", &PROBE, &reason, &error);
    assert(value && reason == BIGIP_SECRET_OK && !error);
    const bigip_bytes bytes = bigip_secret_value_bytes(value);
    assert(bytes.length == strlen(SECRET) && memcmp(bytes.data, SECRET, bytes.length) == 0);
    bigip_secret_value_free(value);
    assert(bigip_secret_agent_check(agent, "checkout", &PROBE, &reason, NULL) && vault.calls == 2);

    refuses(agent, "bank", PROBE, BIGIP_SECRET_NOT_ALLOWED, "not_allowed");
    refuses(agent, "checkout", (bigip_secret_token){"other", NULL, NULL}, BIGIP_SECRET_UNKNOWN, "unknown_secret");
    refuses(agent, "checkout", (bigip_secret_token){"kv", "other", NULL}, BIGIP_SECRET_UNKNOWN_SOURCE, "unknown_source");
    refuses(agent, "checkout", (bigip_secret_token){"kv/shop/../a", "vault-prod", NULL},
            BIGIP_SECRET_INVALID_LOCATION, "invalid_location");
    refuses(agent, "checkout", (bigip_secret_token){"sentinel-hunter2!", NULL, NULL},
            BIGIP_SECRET_INVALID_TOKEN, "invalid_token");
    refuses(agent, "checkout", (bigip_secret_token){NULL, NULL, NULL}, BIGIP_SECRET_INVALID_ARGUMENT, "invalid_argument");
    refuses(NULL, "checkout", PROBE, BIGIP_SECRET_INVALID_ARGUMENT, "invalid_argument");
    refuses(empty, "checkout", PROBE, BIGIP_SECRET_NO_RESOLVER, "no_resolver");
    assert(vault.calls == 2);

    // A writer uses the resolver of one application, and gets the reason of the agent.
    const bigip_secret_resolver *checkout = bigip_secret_agent_for_application(agent, "checkout", &error);
    const bigip_secret_resolver *bank = bigip_secret_agent_for_application(agent, "bank", &error);
    assert(checkout && bank && !error && !bigip_secret_agent_for_application(agent, NULL, NULL));
    gives(checkout, PROBE, SECRET);
    fails(bank, PROBE, BIGIP_SECRET_NOT_ALLOWED, "not_allowed");
    const bigip_secret_lookup lookup = {.location = "checkout-probe"};
    assert(!bigip_secret_resolver_resolve(bank, &lookup, &reason, &error));
    check_reason(NULL, reason, error, BIGIP_SECRET_NOT_ALLOWED, "not_allowed");
    check_writer(checkout, &vault);

    vault.value = NULL;
    refuses(agent, "checkout", PROBE, BIGIP_SECRET_RESOLVER_FAILED, "resolver_failed");
    vault.value = "";
    refuses(agent, "checkout", PROBE, BIGIP_SECRET_INVALID_VALUE, "invalid_value");
    vault.value = "$M$ab$sentinel-hunter2";
    refuses(agent, "checkout", PROBE, BIGIP_SECRET_INVALID_VALUE, "invalid_value");
    vault.value = "sentinel-hunter2\xff";
    refuses(agent, "checkout", PROBE, BIGIP_SECRET_INVALID_VALUE, "invalid_value");
    vault.absent = true;
    refuses(agent, "checkout", PROBE, BIGIP_SECRET_NOT_FOUND, "not_found");
    bigip_secret_agent_free(agent);
    fails(checkout, PROBE, BIGIP_SECRET_NOT_FOUND, "not_found");

    // A chain asks the next resolver if the source does not have the secret, but not after a refusal.
    const bigip_secret_resolver *next = bigip_secret_resolver_new(echo, NULL, NULL, &error);
    const bigip_secret_resolver *absent[] = {checkout, next}, *refused[] = {bank, next};
    const bigip_secret_resolver *continues = bigip_secret_resolver_chain(absent, 2, &error);
    const bigip_secret_resolver *stops = bigip_secret_resolver_chain(refused, 2, &error);
    assert(next && continues && stops && !error);
    gives(continues, PROBE, "checkout-probe");
    fails(stops, PROBE, BIGIP_SECRET_NOT_ALLOWED, "not_allowed");
    bigip_secret_resolver_free(continues);
    bigip_secret_resolver_free(stops);
    bigip_secret_resolver_free(next);
    bigip_secret_resolver_free(bank);
    assert(vault.releases == 0);
    bigip_secret_resolver_free(checkout); // the last object that uses the store
    assert(vault.releases == 1);

    // The example finds the secrets of a correct manifest.
    const char manifest[] = "{\"application\": \"sentinel-hunter2\"}";
    assert(!bigip_estate_secrets_new((bigip_bytes){(const uint8_t *)manifest, sizeof manifest - 1}, &error));
    assert(error && !strstr(error, SECRET));
    bigip_parse_error_free(error);
    bigip_estate_secret item;
    assert(!bigip_estate_secret_at(NULL, 0, &item) && !bigip_estate_secrets_application(NULL));
    assert(!bigip_secret_reason_name(0) && !bigip_secret_reason_name(BIGIP_SECRET_INVALID_ARGUMENT + 1));
    assert(bigip_secret_value_bytes(NULL).length == 0 && !bigip_secret_answer_set(NULL, "a", 1));
    bigip_secret_agent_free(empty);
    bigip_secret_agent_free(NULL);
    bigip_secret_value_free(NULL);
    bigip_secret_lookup_free(NULL);
    bigip_secret_map_free(NULL);
    bigip_estate_secrets_free(NULL);
    return 0;
}
