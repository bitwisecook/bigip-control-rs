// SPDX-License-Identifier: MIT

#include "../connect.h"

#include <inttypes.h>

static void print_text(bigip_bytes text) {
    if (text.length != 0) fwrite(text.data, 1, text.length, stdout);
}

static void print_counter(bigip_optional_counter counter) {
    if (counter.present) printf(" %" PRIu64, counter.value);
    else fputs(" -", stdout);
}

int main(int argc, char **argv) {
    if (argc != 2) stop("usage: sample_timing RULE");
    bigip_driver *driver = open_rest();
    bigip_providers *providers = open_providers();
    bigip_timing_sample *sample = NULL;
    bigip_error *error = NULL;
    check(bigip_driver_sample_rule_timing(driver, providers, argv[1], NULL, &sample, &error), &error);
    bigip_providers_free(providers);
    bigip_driver_free(driver);
    bigip_timing_device device;
    if (!bigip_timing_sample_device(sample, &device)) {
        bigip_timing_sample_free(sample);
        return EXIT_FAILURE;
    }
    print_text(device.member);
    putchar(' ');
    print_text(device.version);
    putchar(' ');
    print_text(device.build);
    putchar('\n');

    const bigip_rule_timing *timing = bigip_timing_sample_rule(sample);
    bigip_bytes warning;
    if (bigip_rule_timing_warning(timing, &warning)) print_text(warning);
    else putchar('-');
    putchar('\n');
    for (size_t i = 0; i < bigip_rule_timing_event_count(timing); ++i) {
        bigip_timing_event row;
        if (!bigip_rule_timing_event(timing, i, &row)) {
            bigip_timing_sample_free(sample);
            return EXIT_FAILURE;
        }
        print_text(row.event);
        print_counter(row.executions);
        print_counter(row.min_cycles);
        print_counter(row.aborts);
        putchar('\n');
    }
    bigip_timing_sample_free(sample);
    return EXIT_SUCCESS;
}
