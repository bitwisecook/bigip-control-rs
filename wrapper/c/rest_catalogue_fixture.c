// SPDX-License-Identifier: MIT

#define _POSIX_C_SOURCE 200809L
#include "c/bigip.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int print_target(char *line) {
    size_t count = 0;
    for (const char *cursor = line; *cursor; ++cursor) {
        if (*cursor == '\t') {
            ++count;
        }
    }
    const char **parameters = calloc(count + 1, sizeof(*parameters));
    if (!parameters) {
        perror("REST fixture parameters");
        return EXIT_FAILURE;
    }
    char *next = NULL;
    const char *route = strtok_r(line, "\t\n", &next);
    for (size_t index = 0; index < count; ++index) {
        parameters[index] = strtok_r(NULL, "\t\n", &next);
    }
    const bigip_rest_request request = {
        .route = route, .parameters = parameters, .parameter_count = count,
    };
    char *error = NULL;
    char *target = bigip_rest_request_target(&request, &error);
    free(parameters);
    if (!target) {
        fprintf(stderr, "%s\n", error ? error : "Cannot bind REST route");
        bigip_parse_error_free(error);
        return EXIT_FAILURE;
    }
    puts(target);
    bigip_parse_error_free(target);
    return EXIT_SUCCESS;
}

int main(void) {
    char *line = NULL;
    size_t capacity = 0;
    int status = EXIT_SUCCESS;
    while (status == EXIT_SUCCESS && getline(&line, &capacity, stdin) >= 0) {
        status = print_target(line);
    }
    free(line);
    return ferror(stdin) ? EXIT_FAILURE : status;
}
