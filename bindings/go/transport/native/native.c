/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

//go:build cgo

#include "native.h"
#include "_cgo_export.h"

static bool send_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    return bigipGoSend((uintptr_t)context, (bigip_rest_message *)request, answer);
}

char *bigip_go_invoke(uintptr_t handle, const char *request, bool verifies) {
    const bigip_rest_driver *driver = bigip_rest_driver_new(send_request, (void *)handle, NULL, NULL);
    bigip_rest_driver_set_verifies_tls(driver, verifies);
    char *reply = bigip_rest_driver_invoke(driver, request);
    bigip_rest_driver_free(driver);
    return reply;
}
