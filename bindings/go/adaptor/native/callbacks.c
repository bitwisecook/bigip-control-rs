/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

//go:build cgo

#include "callbacks.h"
#include "_cgo_export.h"

static bool send_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    return bigipGoExchangeSend((uintptr_t)context, (bigip_rest_message *)request, answer);
}

static bool resolve(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    return bigipGoResolverResolve((uintptr_t)context, (bigip_secret_lookup *)lookup, answer);
}

static bool credentials(void *context, const char *authority, const char *account, bigip_secret_answer *answer) {
    return bigipGoCredentials((uintptr_t)context, (char *)authority, (char *)account, answer);
}

static void release(void *context) {
    bigipGoHandleRelease((uintptr_t)context);
}

const bigip_exchange *bigip_go_exchange(uintptr_t handle) {
    return bigip_exchange_new(send_request, (void *)handle, release, NULL);
}

const bigip_secret_resolver *bigip_go_secret_resolver(uintptr_t handle) {
    return bigip_secret_resolver_new(resolve, (void *)handle, release, NULL);
}

bool bigip_go_set_credentials(bigip_providers *providers, uintptr_t handle) {
    return bigip_providers_set_credentials(providers, credentials, (void *)handle, release);
}

static bool ucs_write(void *context, bigip_bytes part) {
    return bigipGoUCSWrite((uintptr_t)context, part);
}

static bool ucs_flush(void *context) {
    return bigipGoUCSFlush((uintptr_t)context);
}

bigip_result bigip_go_download_encrypted_ucs(const bigip_device *device,
    const bigip_encrypted_ucs_request *request, uint64_t max_bytes, uintptr_t handle,
    const bigip_call *call, bigip_ucs_receipt **receipt, bigip_error **error) {
    const bigip_ucs_writer writer = {(void *)handle, ucs_write, ucs_flush};
    return bigip_device_download_encrypted_ucs(device, request, max_bytes, &writer, call, receipt, error);
}

