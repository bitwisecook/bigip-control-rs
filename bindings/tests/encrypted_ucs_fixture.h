/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#ifndef BIGIP_ENCRYPTED_UCS_FIXTURE_H
#define BIGIP_ENCRYPTED_UCS_FIXTURE_H

#include <assert.h>
#include <string.h>

/* Synthetic format marker and bytes. This is not a real archive. */
#define UCS_TEST_BODY "\214verified archive body tail"
#define UCS_TEST_SHA256 "eeabad3075bbd3baa0bfbc6dcba564f18bcb41a8d4bbdcb06118ec0d3d74d9c8"
#define UCS_TEST_SIZE 27u
#define UCS_TEST_FIRST 22u
#define UCS_TEST_MEMBER "machineId:edge"
#define UCS_TEST_VERSION "21.1.0.4"
#define UCS_TEST_BUILD "0.0.3"

typedef struct {
    unsigned downloads;
    bool changed;
} UcsStreamFixture;

typedef struct {
    const char *body;
    size_t size;
    const char *range;
} UcsStreamReply;

static inline void ucs_fixture_read(UcsStreamFixture *fixture, const char *path, const char *range,
                                    UcsStreamReply *reply) {
    reply->range = NULL;
    if (strcmp(path, "/mgmt/tm/auth/user/ucs-reader") == 0) {
        reply->body = "{\"partitionAccess\":[{\"name\":\"all-partitions\",\"role\":\"admin\"}]}";
    } else if (strcmp(path, "/mgmt/tm/sys/version") == 0) {
        reply->body = "{\"entries\":{\"version\":{\"nestedStats\":{\"entries\":{"
                      "\"Version\":{\"description\":\"" UCS_TEST_VERSION "\"},"
                      "\"Build\":{\"description\":\"" UCS_TEST_BUILD "\"}}}}}}";
    } else if (strcmp(path, "/mgmt/tm/cm/device") == 0) {
        reply->body = "{\"items\":[{\"selfDevice\":true,\"machineId\":\"edge\"}]}";
    } else {
        assert(strcmp(path, "/mgmt/shared/file-transfer/ucs-downloads/reviewed.ucs") == 0);
        const unsigned part = fixture->downloads++;
        assert(range != NULL);
        if (part == 0) {
            assert(strcmp(range, "0-26/0") == 0);
            reply->range = "0-21/27";
            reply->body = UCS_TEST_BODY;
            reply->size = UCS_TEST_FIRST;
        } else {
            assert(part == 1 && strcmp(range, "22-26/0") == 0);
            reply->range = "22-26/27";
            reply->body = fixture->changed ? " fail" : " tail";
            reply->size = 5u;
        }
        return;
    }
    reply->size = strlen(reply->body);
}

#endif
