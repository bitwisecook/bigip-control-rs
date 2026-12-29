// SPDX-License-Identifier: MIT

#ifndef BIGIP_EXAMPLE_CONNECT_H
#define BIGIP_EXAMPLE_CONNECT_H

// Opens a driver for the device in the environment. A failure stops the program.

#include "c/bigip.h"
#include "c/bigip/model/kinds.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static inline _Noreturn void stop(const char *reason) {
    fprintf(stderr, "%s\n", reason);
    exit(EXIT_FAILURE);
}

// It takes the address of the error, because C can evaluate the arguments in any order.
static inline void check(bigip_result result, bigip_error **error) {
    if (result == BIGIP_SUCCEEDED) return;
    fprintf(stderr, "%s: %s\n", bigip_error_code(*error), bigip_error_message(*error));
    bigip_error_free(*error);
    exit(EXIT_FAILURE);
}

// True if a getter gave a value. It is false for a field that is not set, and after the last item of a
// list. An error stops the program.
static inline bool got(bigip_got found, bigip_error **error) {
    if (found == BIGIP_GOT_FAILED) check(BIGIP_FAILED, error);
    return found == BIGIP_GOT_VALUE;
}

// The text of a file. The caller frees it.
static inline char *read_text(const char *path) {
    FILE *file = fopen(path, "rb");
    if (!file || fseek(file, 0, SEEK_END) != 0) stop("Cannot open the file");
    const long size = ftell(file);
    char *text = size < 0 ? NULL : calloc((size_t)size + 1, 1);
    rewind(file);
    if (!text || fread(text, 1, (size_t)size, file) != (size_t)size) stop("Cannot read the file");
    fclose(file);
    return text;
}

static inline const char *setting(const char *name, const char *fallback) {
    const char *value = getenv(name);
    if (value && *value) return value;
    if (!fallback) {
        fprintf(stderr, "Set %s\n", name);
        exit(EXIT_FAILURE);
    }
    return fallback;
}

// The library asks for the password at each login.
static inline bool give_password(void *context, const char *authority, const char *account,
                                 bigip_secret_answer *answer) {
    (void)context;
    (void)authority;
    (void)account;
    const char *password = getenv("BIGIP_PASSWORD");
    return password && bigip_secret_answer_set(answer, password, strlen(password));
}

static inline bigip_providers *open_providers(void) {
    bigip_providers *providers = bigip_providers_in_memory();
    if (!bigip_providers_set_credentials(providers, give_password, NULL, NULL)) stop("Cannot set the credentials");
    return providers;
}

// The authority of BIGIP_HOST: a port follows the host, and an IPv6 address has brackets.
static inline void authority_of(char *output, size_t size, const char *port) {
    const char *host = setting("BIGIP_HOST", NULL);
    const bool bare = strchr(host, ':') && host[0] != '[';
    const int length = snprintf(output, size, "%s%s%s:%s", bare ? "[" : "", host, bare ? "]" : "", port);
    if (length < 0 || (size_t)length >= size) stop("BIGIP_HOST is too long");
}

static inline bigip_connection *open_https(void) {
    char authority[1024];
    authority_of(authority, sizeof authority, setting("BIGIP_REST_PORT", "443"));
    const bool fixture = strcmp(setting("BIGIP_HOST", NULL), "127.0.0.1") == 0 &&
                         strcmp(setting("BIGIP_REST_TEST_INSECURE", "0"), "1") == 0;
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    // BIGIP_CA_FILE is the certificate authority of your company or lab, if it is not a public one.
    const bigip_tls_options tls = {.insecure_skip_verify = fixture, .ca_file = getenv("BIGIP_CA_FILE")};
    check(bigip_connection_https(authority, setting("BIGIP_USERNAME", NULL), &tls, &connection, &error), &error);
    return connection;
}

static inline bigip_driver *open_rest(void) {
    bigip_connection *connection = open_https();
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    check(bigip_driver_rest(connection, &driver, &error), &error);
    bigip_connection_free(connection);
    return driver;
}

// An archive in a file. The format is scf, ucs or qkview.
static inline bigip_driver *open_archive(const char *format, const char *path) {
    bigip_connection *connection = NULL;
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    check(bigip_connection_file(path, &connection, &error), &error);
    check(bigip_driver_archive_with_options(connection, format, NULL, &driver, &error), &error);
    bigip_connection_free(connection);
    return driver;
}

// tmsh over "ssh", or over "rest": the shell of iControl REST.
static inline bigip_driver *open_tmsh(const char *transport) {
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    if (strcmp(transport, "ssh") == 0) {
        char authority[1024];
        authority_of(authority, sizeof authority, setting("BIGIP_SSH_PORT", "22"));
        check(bigip_connection_ssh(authority, setting("BIGIP_USERNAME", NULL), setting("BIGIP_KNOWN_HOSTS", NULL),
                                   &connection, &error), &error);
    } else if (strcmp(transport, "rest") == 0) {
        bigip_connection *https = open_https();
        check(bigip_connection_shell_over_rest(https, &connection, &error), &error);
        bigip_connection_free(https);
    } else {
        stop("BIGIP_TMSH_TRANSPORT must be ssh or rest");
    }
    bigip_driver *driver = NULL;
    check(bigip_driver_tmsh(connection, &driver, &error), &error);
    bigip_connection_free(connection);
    return driver;
}

// Opens an adaptor with one driver, and gives its device. It frees the driver.
static inline bigip_device *open_device(bigip_driver *driver) {
    bigip_drivers *drivers = bigip_drivers_new();
    bigip_providers *providers = open_providers();
    bigip_adaptor *adaptor = NULL;
    bigip_device *device = NULL;
    bigip_error *error = NULL;
    check(bigip_drivers_add(drivers, "site", driver, &error), &error);
    check(bigip_adaptor_open(drivers, providers, NULL, &adaptor, &error), &error);
    check(bigip_adaptor_device(adaptor, "site", &device, &error), &error);
    bigip_adaptor_free(adaptor); // the device keeps what it needs
    bigip_providers_free(providers);
    bigip_drivers_free(drivers);
    bigip_driver_free(driver);
    return device;
}

// Loads the objects of one kind that have these names.
static inline bigip_view *load(const bigip_device *device, const char *kind, const char *const *names, size_t count) {
    bigip_key **keys = calloc(count + 1, sizeof *keys);
    if (!keys) stop("Cannot allocate the keys");
    bigip_error *error = NULL;
    for (size_t i = 0; i < count; ++i) check(bigip_device_key(device, kind, names[i], &keys[i], &error), &error);
    const bigip_load_options options = {.keys = (const bigip_key *const *)keys, .key_count = count};
    bigip_view *view = NULL;
    check(bigip_device_load(device, &options, &view, &error), &error);
    for (size_t i = 0; i < count; ++i) bigip_key_free(keys[i]);
    free(keys);
    return view;
}

// The object of a name in a view, which lends it.
static inline const bigip_observation *object(const bigip_device *device, const bigip_view *view, const char *kind,
                                              const char *name) {
    bigip_key *key = NULL;
    bigip_error *error = NULL;
    check(bigip_device_key(device, kind, name, &key, &error), &error);
    const bigip_observation *found = bigip_view_get(view, key);
    bigip_key_free(key);
    if (!found || bigip_observation_presence(found) != 1) {
        fprintf(stderr, "The device did not give %s %s\n", kind, name);
        exit(EXIT_FAILURE);
    }
    return found;
}

#endif
