/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

//go:build cgo

#include "front.h"
#include "_cgo_export.h"

static bool send_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    return bigipGoFrontSend((uintptr_t)context, (bigip_rest_message *)request, answer);
}

static bool resolve(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    return bigipGoFrontResolve((uintptr_t)context, (bigip_secret_lookup *)lookup, answer);
}

static void release(void *context) {
    bigipGoFrontRelease((uintptr_t)context);
}

const bigip_rest_driver *bigip_go_front_driver(uintptr_t handle) {
    return bigip_rest_driver_new(send_request, (void *)handle, release, NULL);
}

const bigip_secret_resolver *bigip_go_front_resolver(uintptr_t handle) {
    return bigip_secret_resolver_new(resolve, (void *)handle, release, NULL);
}
