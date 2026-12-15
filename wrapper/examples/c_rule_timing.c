// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>

static uint8_t *read_document(FILE *file, size_t *length) {
    if (fseek(file, 0, SEEK_END) != 0) return NULL;
    long size = ftell(file);
    if (size < 0 || fseek(file, 0, SEEK_SET) != 0) return NULL;
    *length = (size_t)size;
    uint8_t *data = malloc(*length + 1);
    if (data != NULL && fread(data, 1, *length, file) != *length) {
        free(data);
        return NULL;
    }
    return data;
}

static void print_counter(bigip_optional_counter counter) {
    if (counter.present) printf(" %" PRIu64, counter.value);
    else fputs(" -", stdout);
}

int main(int argc, char **argv) {
    if (argc != 3) {
        fputs("usage: rule-timing RULE STATS.json\n", stderr);
        return EXIT_FAILURE;
    }
    FILE *file = fopen(argv[2], "rb");
    if (file == NULL) {
        perror(argv[2]);
        return EXIT_FAILURE;
    }
    size_t length = 0;
    uint8_t *data = read_document(file, &length);
    fclose(file);
    if (data == NULL) {
        fprintf(stderr, "Cannot read %s\n", argv[2]);
        return EXIT_FAILURE;
    }
    char *error = NULL;
    const bigip_rule_timing *timing = bigip_parse_rule_timing(argv[1], (bigip_bytes){data, length}, &error);
    free(data);
    if (timing == NULL) {
        fprintf(stderr, "%s\n", error ? error : "Cannot decode BIG-IP rule timing");
        bigip_parse_error_free(error);
        return EXIT_FAILURE;
    }
    for (size_t i = 0; i < bigip_rule_timing_event_count(timing); ++i) {
        bigip_timing_event row;
        if (!bigip_rule_timing_event(timing, i, &row)) {
            bigip_rule_timing_free(timing);
            return EXIT_FAILURE;
        }
        fwrite(row.event.data, 1, row.event.length, stdout);
        print_counter(row.executions);
        print_counter(row.min_cycles);
        print_counter(row.aborts);
        putchar('\n');
    }
    bigip_rule_timing_free(timing);
    return EXIT_SUCCESS;
}
