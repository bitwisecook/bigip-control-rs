// SPDX-License-Identifier: MIT

// Plan the move of the traffic of an application from one version to a new one, in stages.
//
// The program makes only the plan. It does not connect to a device.
//
//   ./rollout release.json

#include "c/bigip.h"

#include <stdio.h>
#include <stdlib.h>

static void check(bool success, const char *reason) {
    if (!success) {
        fprintf(stderr, "%s\n", reason);
        exit(EXIT_FAILURE);
    }
}

// Reads the description of the release, and makes the plan. The blue version is the old one, and the
// green version is the new one.
static const bigip_release_plan *read_plan(const char *path) {
    FILE *source = fopen(path, "rb");
    check(source != NULL, "cannot open release document");
    check(fseek(source, 0, SEEK_END) == 0, "cannot size release document");
    const long length = ftell(source);
    check(length > 0 && (uintmax_t)length <= SIZE_MAX, "invalid release document size");
    rewind(source);
    const size_t size = (size_t)length;
    uint8_t *document = malloc(size);
    check(document != NULL, "cannot allocate release document");
    check(fread(document, 1, size, source) == size, "cannot read release document");
    fclose(source);

    char *error = NULL;
    const bigip_release_plan *plan = bigip_plan_release((bigip_bytes){document, size}, &error);
    free(document);
    if (plan == NULL) {
        fprintf(stderr, "%s\n", error ? error : "cannot plan release");
        bigip_parse_error_free(error);
        exit(EXIT_FAILURE);
    }
    return plan;
}

// Text from the library has a length, and no zero at its end.
static void text(bigip_bytes value) {
    if (value.length != 0) fwrite(value.data, 1, value.length, stdout);
}

int main(int argc, char **argv) {
    check(argc == 2, "usage: c_rollout RELEASE.json");
    // Make the plan, and show which version the release replaces.
    const bigip_release_plan *plan = read_plan(argv[1]);
    bigip_release_info info;
    check(bigip_release_plan_info(plan, &info), "cannot read release plan");

    printf("application ");
    text(info.application);
    fputs(" from ", stdout);
    text(info.blue_revision);
    fputs(" to ", stdout);
    text(info.green_revision);
    fputc('\n', stdout);

    // Show the stages. A blue/green release has one stage, and a canary has more.
    for (size_t stage_index = 0; stage_index < info.stage_count; ++stage_index) {
        bigip_release_stage stage;
        check(bigip_release_stage_at(plan, stage_index, &stage), "cannot read release stage");
        for (size_t index = 0; index < stage.allocation_count; ++index) {
            bigip_release_allocation allocation;
            check(bigip_release_allocation_at(plan, stage_index, index, &allocation), "cannot read allocation");
            // Show how much traffic each version gets, before and after the stage. 10000 is all the traffic.
            printf("stage %zu %s ", stage.number, stage.promotion ? "promotion" : "canary");
            text(allocation.site);
            fputc(' ', stdout);
            text(allocation.ingress.name);
            for (unsigned side = 0; side < 2; ++side) {
                const bool after = side != 0;
                fputs(after ? " after" : " before", stdout);
                const size_t count = after ? allocation.after_count : allocation.before_count;
                for (size_t offset = 0; offset < count; ++offset) {
                    bigip_release_target target;
                    check(bigip_release_target_at(plan, stage_index, index, after, offset, &target), "cannot read target");
                    fputc(' ', stdout);
                    text(target.object.name);
                    printf(":%u", (unsigned)target.basis_points);
                }
            }
            fputc('\n', stdout);
        }
        // Show the changes of the stage, in the order that the links between the objects need.
        for (size_t index = 0; index < stage.step_count; ++index) {
            bigip_release_step step;
            check(bigip_release_step_at(plan, stage_index, index, &step), "cannot read estate step");
            printf("step %zu %s ", stage.number, step.activation ? "activate" : "prepare");
            text(step.object.authority);
            fputc(' ', stdout);
            text(step.object.name);
            for (size_t item = 0; item < step.requires_count; ++item) {
                bigip_plan_object dependency;
                check(bigip_release_dependency_at(plan, stage_index, index, item, &dependency), "cannot read prerequisite");
                fputs(" requires ", stdout);
                text(dependency.authority);
                fputc(' ', stdout);
                text(dependency.name);
            }
            fputc('\n', stdout);
        }
    }
    // The plan owns all the text above, so release it at the end.
    bigip_release_plan_free(plan);
    return EXIT_SUCCESS;
}
