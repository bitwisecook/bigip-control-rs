// SPDX-License-Identifier: MIT

// Reads the description of a pool through tmsh, and changes it.

#include "c/bigip.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const char *setting(const char *name, const char *fallback) {
    const char *value = getenv(name);
    if (value && *value) return value;
    if (!fallback) {
        fprintf(stderr, "Set %s\n", name);
        exit(EXIT_FAILURE);
    }
    return fallback;
}

static uint16_t port(const char *name, const char *fallback) {
    char *end = NULL;
    long value = strtol(setting(name, fallback), &end, 10);
    if (value < 1 || value > UINT16_MAX || *end) {
        fprintf(stderr, "%s is not a port\n", name);
        exit(EXIT_FAILURE);
    }
    return (uint16_t)value;
}

static const bigip_writer *open_device(char **error) {
    const char *host = setting("BIGIP_HOST", NULL), *username = setting("BIGIP_USERNAME", NULL);
    const char *password = setting("BIGIP_PASSWORD", NULL);
    if (strcmp(setting("BIGIP_TMSH_TRANSPORT", "ssh"), "rest") == 0) {
        const bigip_rest_options options = {
            .host = host, .username = username, .password = password, .port = port("BIGIP_REST_PORT", "443"),
            .insecure = strcmp(host, "127.0.0.1") == 0 && strcmp(setting("BIGIP_REST_TEST_INSECURE", "0"), "1") == 0,
        };
        return bigip_writer_open_rest(&options, NULL, error);
    }
    const bigip_ssh_options options = {
        .host = host, .username = username, .password = password,
        .known_hosts = setting("BIGIP_KNOWN_HOSTS", NULL), .port = port("BIGIP_SSH_PORT", "22"),
    };
    return bigip_writer_open_ssh(&options, NULL, error);
}

static bool equals(bigip_bytes text, const char *expected) {
    return text.length == strlen(expected) && memcmp(text.data, expected, text.length) == 0;
}

static bool show(const bigip_writer *device, const char *pool, char **error) {
    const bigip_tmsh_query query = {.action = BIGIP_TMSH_LIST, .component = "ltm pool", .name = pool};
    const bigip_tmsh_output *output = bigip_writer_tmsh(device, &query, error);
    if (!output) return false;
    bigip_tmsh_setting setting;
    for (size_t i = 0; bigip_tmsh_output_setting(output, 0, i, &setting); ++i) {
        if (equals(setting.name, "description")) {
            printf("%s has description %.*s\n", pool, (int)setting.value.length, (const char *)setting.value.data);
        }
    }
    bigip_tmsh_output_free(output);
    return true;
}

static bool change(const bigip_writer *device, const char *pool, const char *description,
                   bigip_tmsh_delivery *delivery, char **error) {
    const bigip_tmsh_argument arguments[] = {
        {.kind = BIGIP_TMSH_WORD, .word = "description"}, {.kind = BIGIP_TMSH_WORD, .word = description},
    };
    const bigip_tmsh_command command = {
        .verb = BIGIP_TMSH_MODIFY, .component = "ltm pool", .name = pool, .arguments = arguments, .argument_count = 2,
    };
    // The device finds the errors, and changes nothing.
    if (!bigip_tmsh_transaction(device, &command, 1, BIGIP_TMSH_VALIDATE, 0, delivery, error)) return false;
    const bigip_tmsh_output *output = bigip_tmsh_run(device, &command, 0, delivery, error);
    bigip_tmsh_output_free(output);
    return output != NULL;
}

int main(int argc, char **argv) {
    if (argc != 3) {
        fputs("usage: tmsh_change POOL DESCRIPTION\n", stderr);
        return EXIT_FAILURE;
    }
    static const char *const deliveries[] = {"failed", "not sent", "maybe delivered", "answered"};
    const char *pool = argv[1];
    char *error = NULL;
    bigip_tmsh_delivery delivery = 0;
    const bigip_writer *device = open_device(&error);
    bool is_changed = device && show(device, pool, &error) && change(device, pool, argv[2], &delivery, &error) &&
        show(device, pool, &error);
    bigip_writer_free(device);
    if (is_changed) return EXIT_SUCCESS;
    fprintf(stderr, "%s: %s\n", deliveries[delivery], error ? error : "The request failed");
    bigip_parse_error_free(error);
    return EXIT_FAILURE;
}
