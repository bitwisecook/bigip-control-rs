// SPDX-License-Identifier: MIT

// Change an application on more than one device, and show what happens when one device refuses.
//
// The program uses devices in memory, and changes no real device. The file has the application.
// With --preview, the program shows only the steps.
//
//   ./estate --preview fixtures/estate/checkout-rehearsal.json

#include "c/bigip.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void check(bool success, const char *reason) {
    if (!success) {
        fprintf(stderr, "%s\n", reason);
        exit(EXIT_FAILURE);
    }
}

// Reads the file of the application.
static uint8_t *read_document(const char *path, size_t *size) {
    FILE *source = fopen(path, "rb");
    check(source != NULL, "cannot open fixture");
    check(fseek(source, 0, SEEK_END) == 0, "cannot size fixture");
    const long length = ftell(source);
    check(length > 0 && (uintmax_t)length <= SIZE_MAX, "invalid fixture size");
    rewind(source);
    *size = (size_t)length;
    uint8_t *document = malloc(*size);
    check(document != NULL, "cannot allocate fixture");
    check(fread(document, 1, *size, source) == *size, "cannot read fixture");
    fclose(source);
    return document;
}

static void text(bigip_bytes value) {
    if (value.length != 0) fwrite(value.data, 1, value.length, stdout);
}

static void object(bigip_plan_object id) {
    text(id.authority);
    fputc(' ', stdout);
    text(id.name);
}

static void fail(char *error) {
    fprintf(stderr, "%s\n", error ? error : "cannot run fixture");
    bigip_parse_error_free(error);
    exit(EXIT_FAILURE);
}

// Shows each step with its device and its object. A preview sends nothing.
static void preview(bigip_bytes document) {
    char *error = NULL;
    const bigip_estate_preview *plan = bigip_fixture_preview(document, &error);
    if (!plan) fail(error);
    size_t count;
    check(bigip_fixture_preview_count(plan, &count), "cannot read fixture preview");
    const char *actions[] = {"invalid", "create", "update", "already_satisfied", "blocked"};
    for (size_t index = 0; index < count; ++index) {
        bigip_preview_step step;
        check(bigip_fixture_preview_at(plan, index, &step), "cannot read preview step");
        printf("preview %s %s ", actions[step.action], step.activation ? "activate" : "prepare");
        object(step.object);
        for (size_t offset = 0; offset < step.requires_count; ++offset) {
            bigip_plan_object dependency;
            check(bigip_fixture_preview_dependency_at(plan, index, offset, &dependency), "cannot read prerequisite");
            fputs(" requires ", stdout);
            object(dependency);
        }
        if (step.reason.length != 0) {
            fputs(" reason ", stdout);
            text(step.reason);
        }
        fputc('\n', stdout);
    }
    bigip_fixture_preview_free(plan);
}

int main(int argc, char **argv) {
    const bool preview_only = argc == 3 && strcmp(argv[1], "--preview") == 0;
    check(argc == 2 || preview_only, "usage: c_estate [--preview] CHECKOUT_FIXTURE.json");
    size_t size;
    uint8_t *data = read_document(argv[argc - 1], &size);
    bigip_bytes document = {data, size};
    if (preview_only) {
        preview(document);
        free(data);
        return EXIT_SUCCESS;
    }
    // Examine the full plan before the first change. A blocker is a reason that the plan cannot run.
    char *error = NULL;
    const bigip_fixture_check *preflight = bigip_fixture_preflight(document, &error);
    if (!preflight) fail(error);
    size_t count;
    check(bigip_fixture_blocker_count(preflight, &count), "cannot read fixture preflight");
    printf("blockers %zu\n", count);
    for (size_t index = 0; index < count; ++index) {
        bigip_fixture_blocker blocker;
        check(bigip_fixture_blocker_at(preflight, index, &blocker), "cannot read fixture blocker");
        fputs("blocker ", stdout);
        if (blocker.has_object) {
            object(blocker.object);
            fputc(' ', stdout);
        }
        text(blocker.reason);
        fputc('\n', stdout);
    }
    bigip_fixture_check_free(preflight);
    if (count != 0) {
        free(data);
        return EXIT_SUCCESS;
    }

    // Run the plan. If a device refuses a step, the library puts back the old values on the other devices.
    const bigip_fixture_outcome *outcome = bigip_fixture_rehearse(document, &error);
    free(data);
    if (!outcome) fail(error);
    bigip_fixture_info info;
    check(bigip_fixture_outcome_info(outcome, &info), "cannot read fixture outcome");
    const char *modes[] = {"invalid", "apply", "rollback", "complete", "rolled_back"};
    printf("mode %s\n", modes[info.mode]);
    if (info.failure.length != 0) {
        fputs("failure ", stdout);
        text(info.failure);
        fputc('\n', stdout);
    }
    // Show each write, and tell if the device accepted it.
    for (size_t index = 0; index < info.write_count; ++index) {
        bigip_fixture_receipt write;
        check(bigip_fixture_write_at(outcome, index, &write), "cannot read write receipt");
        printf("%s ", write.restoring ? "restore" : "apply");
        object(write.object);
        printf(" %s\n", write.applied ? "accepted" : "rejected");
    }
    // Make sure that no change stays half done. A pending object did not get its old value back.
    for (size_t index = 0; index < info.pending_count; ++index) {
        bigip_plan_object pending;
        check(bigip_fixture_pending_at(outcome, index, &pending), "cannot read pending object");
        fputs("pending ", stdout);
        object(pending);
        fputc('\n', stdout);
    }
    // Show the state of each object at the end.
    for (size_t index = 0; index < info.observation_count; ++index) {
        bigip_fixture_observation observation;
        check(bigip_fixture_observation_at(outcome, index, &observation), "cannot read final observation");
        printf("observed %u ", (unsigned)observation.state);
        object(observation.object);
        if (observation.configuration_json.length) {
            fputs(" configuration ", stdout);
            text(observation.configuration_json);
        }
        fputc('\n', stdout);
    }
    bigip_fixture_outcome_free(outcome);
    return EXIT_SUCCESS;
}
