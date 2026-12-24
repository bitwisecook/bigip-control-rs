// SPDX-License-Identifier: MIT

// Make sure that an agent can supply the secrets of a plan.
//
// The program shows the size of each secret, and never its value. It does not connect to a device.
//
//   ./secrets agent.toml manifest.json

#include "c/bigip.h"

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static char *read_file(const char *path, size_t *length) {
    char *text = NULL;
    FILE *file = fopen(path, "rb");
    if (!file) return NULL;
    long size = fseek(file, 0, SEEK_END) == 0 ? ftell(file) : -1;
    if (size >= 0 && fseek(file, 0, SEEK_SET) == 0 && (text = malloc((size_t)size + 1)) != NULL) {
        *length = fread(text, 1, (size_t)size, file);
        text[*length] = '\0';
    }
    fclose(file);
    return text;
}

// Reads a secret that another program, for example Vault Agent, writes to a file.
static bool mounted_file(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    (void)context;
    const char *directory = bigip_secret_lookup_setting(lookup, "directory");
    char path[4096];
    int size = directory ? snprintf(path, sizeof path, "%s/%s", directory, lookup->location) : -1;
    if (size < 0 || (size_t)size >= sizeof path) return false;
    FILE *file = fopen(path, "rb");
    if (!file) return errno == ENOENT; // without a value, this source does not have the secret
    setvbuf(file, NULL, _IONBF, 0); // stdio then keeps no copy of the secret
    unsigned char secret[4096];
    size_t length = fread(secret, 1, sizeof secret, file);
    bool complete = !ferror(file) && length < sizeof secret;
    fclose(file);
    if (complete && length != 0 && secret[length - 1] == '\n') --length;
    bool stored = complete && bigip_secret_answer_set(answer, secret, length);
    volatile unsigned char *copy = secret;
    for (size_t i = 0; i < sizeof secret; ++i) copy[i] = 0;
    return stored;
}

static void print_token(const bigip_secret_token *token) {
    fputs(token->secret, stdout);
    if (token->source) printf(" in %s", token->source);
    if (token->version) printf(" version %s", token->version);
}

static int fail(char *error) {
    fprintf(stderr, "%s\n", error ? error : "The request failed");
    bigip_parse_error_free(error);
    return EXIT_FAILURE;
}

// Gets the secrets that the plan needs, for each device.
static int check(const bigip_secret_agent *agent, const char *manifest, size_t length) {
    char *error = NULL;
    const bigip_estate_secrets *secrets =
        bigip_estate_secrets_new((bigip_bytes){(const uint8_t *)manifest, length}, &error);
    if (!secrets) return fail(error);
    const char *application = bigip_estate_secrets_application(secrets);
    bigip_estate_secret item;
    for (size_t i = 0; bigip_estate_secret_at(secrets, i, &item); ++i) {
        printf("%s ", item.authority);
        print_token(&item.token);
        // Ask the agent for the value. A refusal has a reason, for example "denied".
        bigip_secret_reason reason;
        const bigip_secret_value *value =
            bigip_secret_agent_get(agent, application, &item.token, &reason, NULL);
        if (value) {
            printf(" %zu bytes\n", bigip_secret_value_bytes(value).length);
        } else {
            printf(" %s\n", bigip_secret_reason_name(reason));
        }
        bigip_secret_value_free(value);
    }
    bigip_estate_secrets_free(secrets);
    return EXIT_SUCCESS;
}

int main(int argc, char **argv) {
    if (argc != 3) {
        fputs("usage: secrets agent.toml manifest.json\n", stderr);
        return EXIT_FAILURE;
    }
    size_t map_length = 0, manifest_length = 0;
    char *text = read_file(argv[1], &map_length);
    char *manifest = read_file(argv[2], &manifest_length);
    int result = EXIT_FAILURE;
    if (!text || !manifest) {
        perror("cannot read the files");
    } else {
        // The map of names tells which source has each secret.
        char *error = NULL;
        const bigip_secret_map *map = bigip_secret_map_parse(text, &error);
        if (!map) {
            fail(error);
        } else {
            // Make an agent from the map. It uses this program's function for the source "file".
            const bigip_secret_resolver *files = bigip_secret_resolver_new(mounted_file, NULL, NULL, &error);
            const bigip_secret_agent_resolver resolver = {"file", files};
            const bigip_secret_agent *agent = files ? bigip_secret_agent_new(map, &resolver, 1, &error) : NULL;
            result = agent ? check(agent, manifest, manifest_length) : fail(error);
            bigip_secret_resolver_free(files);
            bigip_secret_agent_free(agent);
        }
        bigip_secret_map_free(map);
    }
    free(text);
    free(manifest);
    return result;
}
