// SPDX-License-Identifier: MIT

// Show how often each event of an iRule ran, and how many cycles it used, from a connected device.
//
// The program reads a device with iControl REST. It changes nothing. Set BIGIP_HOST, BIGIP_USERNAME
// and BIGIP_PASSWORD.
//
//   ./sample_timing /Common/redirect

#include "../connect.h"

#include <inttypes.h>

static void print_text(bigip_bytes text) {
    if (text.length != 0) fwrite(text.data, 1, text.length, stdout);
}

// The device can leave a counter out. The program then shows "-".
static void print_counter(bigip_optional_counter counter) {
    if (counter.present) printf(" %" PRIu64, counter.value);
    else fputs(" -", stdout);
}

int main(int argc, char **argv) {
    if (argc != 2) stop("usage: sample_timing RULE");
    // Read the counters. The library reads the identity of the device before and after them.
    // If the identity changes, the sample gives an error.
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

    // The sample can have a warning about its counters.
    const bigip_rule_timing *timing = bigip_timing_sample_rule(sample);
    bigip_bytes warning;
    if (bigip_rule_timing_warning(timing, &warning)) print_text(warning);
    else putchar('-');
    putchar('\n');
    // Show one line for each event: the runs, the smallest number of cycles, and the aborts.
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
