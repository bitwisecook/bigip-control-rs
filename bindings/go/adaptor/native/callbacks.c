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

static bool rrd_origin(void *context, bigip_rrd_origin_answer *answer) {
    return bigipGoRRDOrigin((uintptr_t)context, answer);
}

static bool rrd_copy(void *context, const bigip_rrd_origin *expected, bigip_rrd_dataset dataset,
                     size_t limit, bigip_rrd_transfer *transfer) {
    return bigipGoRRDCopy((uintptr_t)context, (bigip_rrd_origin *)expected, dataset, limit, transfer);
}

bigip_result bigip_go_rrd_archive(const bigip_device *device, const bigip_rrd_origin *origin,
    bigip_rrd_dataset dataset, size_t max_bytes, uintptr_t handle, const bigip_call *call,
    bigip_rrd_archive **archive, bigip_error **error) {
    const bigip_rrd_provider provider = {(void *)handle, rrd_origin, rrd_copy};
    return bigip_device_rrd_archive(device, origin, dataset, max_bytes, &provider, call, archive, error);
}

static bool inspect_tls(void *context, uint64_t token, const bigip_tls_inspection_summary *summary) {
    return bigipGoInspectTLS((uintptr_t)context, token, (bigip_tls_inspection_summary *)summary);
}

bigip_result bigip_go_tls_inspect(const char *endpoint, const char *name, uint32_t sni,
    bigip_bytes roots, uint64_t timeout, uintptr_t handle, bigip_tls_handshake **out,
    bigip_error **error) {
    return bigip_tls_inspect_handshake(endpoint, name, sni, roots, timeout, inspect_tls,
        (void *)handle, out, error);
}


bigip_result bigip_go_tls_observe_serving(const bigip_tls_rollout_request *request,
    const bigip_tls_serving_path *path, const char *endpoint, bigip_bytes roots, uint64_t timeout,
    uintptr_t handle, bigip_tls_serving_receipt **out, bigip_error **error) {
    return bigip_tls_observe_serving(request, path, endpoint, roots, timeout, inspect_tls,
        (void *)handle, out, error);
}

static bool observe_associations(void *context, const bigip_association_lookup *lookup,
                                 bigip_association_answer *answer) {
    return bigipGoWorkloadAssociations((uintptr_t)context, (bigip_association_lookup *)lookup, answer);
}

bigip_result bigip_go_workload_associations(const bigip_estate *estate, const bigip_association_lookup *lookup,
    uintptr_t handle, const bigip_call *call, bigip_association_report **report, bigip_error **error) {
    const bigip_association_resolver resolver = {(void *)handle, observe_associations};
    return bigip_estate_workload_associations(estate, lookup, &resolver, call, report, error);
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
