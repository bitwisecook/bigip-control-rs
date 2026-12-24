// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Reads the shared error fixtures from bindings/tests/test_errors.py, one case
// a line: the name, a tab and the record. Prints what the C binding gives for
// each case, as one JSON line, for the checker to compare with the table.

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "../../bigip.h"

static void text(const char *name, const char *value) {
    printf(",\"%s\":", name);
    if (value == NULL) {
        fputs("null", stdout);
        return;
    }
    putchar('"');
    for (const char *c = value; *c; c++) {
        if (*c == '"' || *c == '\\') putchar('\\');
        putchar(*c);
    }
    putchar('"');
}

int main(void) {
    static char line[1 << 20];
    while (fgets(line, sizeof line, stdin) != NULL) {
        char *tab = strchr(line, '\t');
        if (tab == NULL) return 1;
        *tab = '\0';
        bigip_error *error = bigip_error_from_record(tab + 1);
        if (error == NULL) return 2;
        printf("{\"name\":\"%s\"", line);
        text("code", bigip_error_code(error));
        text("class", bigip_error_class(error));
        text("retry", bigip_error_retry(error));
        text("delivery", bigip_error_delivery(error));
        text("device", bigip_error_device(error));
        text("source", bigip_error_source(error));
        text("operation", bigip_error_operation(error));
        const bigip_error *cause = bigip_error_cause(error);
        text("cause", cause == NULL ? NULL : bigip_error_code(cause));
        fputs(",\"outcomes\":[", stdout);
        for (size_t i = 0; i < bigip_error_outcome_count(error); i++) {
            const bigip_error *item = bigip_error_outcome_error(error, i);
            printf("%s[\"%s\",", i == 0 ? "" : ",", bigip_error_outcome_name(error, i));
            printf(item == NULL ? "null" : "\"%s\"", bigip_error_code(item));
            printf(",%s]", bigip_error_retryable(item) ? "true" : "false");
        }
        putchar(']');
        unsigned long long after = bigip_error_retry_after(error);
        printf(",\"retryable\":%s,\"in_doubt\":%s,\"attempts\":%zu",
               bigip_error_retryable(error) ? "true" : "false",
               bigip_error_is_in_doubt(error) ? "true" : "false", bigip_error_attempts(error));
        if (after != 0) printf(",\"retry_after\":%llu", after);
        int number = bigip_error_errno(error);
        const char *name = number == ECONNREFUSED ? "ECONNREFUSED"
                           : number == ECONNRESET ? "ECONNRESET"
                           : number == ENOENT     ? "ENOENT"
                           : number == EEXIST     ? "EEXIST"
                           : number == EACCES     ? "EACCES"
                           : number == EINVAL     ? "EINVAL"
                           : number == EAGAIN     ? "EAGAIN"
                           : number == ECANCELED  ? "ECANCELED"
                           : number == ENOTSUP    ? "ENOTSUP"
                           : number == 0          ? NULL
                                                  : "other";
        text("errno", name);
        puts("}");
        bigip_error_free(error);
    }
    return 0;
}
