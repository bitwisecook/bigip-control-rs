/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#ifndef BIGIP_GO_CALLBACKS_H
#define BIGIP_GO_CALLBACKS_H

#include "bigip.h"

/* Makes an exchange that calls the Go exchange with this handle. The release deletes the handle. */
const bigip_exchange *bigip_go_exchange(uintptr_t handle);
/* Makes a resolver that calls the Go resolver with this handle. The release deletes the handle. */
const bigip_secret_resolver *bigip_go_secret_resolver(uintptr_t handle);
/* Gives the providers the Go credentials function with this handle. The release deletes the handle. */
bool bigip_go_set_credentials(bigip_providers *providers, uintptr_t handle);

/* Calls one synchronous archive export with a Go-owned provider handle. */
bigip_result bigip_go_rrd_archive(const bigip_device *device, const bigip_rrd_origin *origin,
    bigip_rrd_dataset dataset, size_t max_bytes, uintptr_t handle, const bigip_call *call,
    bigip_rrd_archive **archive, bigip_error **error);
/* Invokes one Go inspection using the active native TLS connection. */
bigip_result bigip_go_tls_inspect(const char *endpoint, const char *name, uint32_t sni,
    bigip_bytes roots, uint64_t timeout, uintptr_t handle, bigip_tls_handshake **out,
    bigip_error **error);

/* Collects one rollout receipt using the same scoped Go TLS callback. */
bigip_result bigip_go_tls_observe_serving(const bigip_tls_rollout_request *request,
    const bigip_tls_serving_path *path, const char *endpoint, bigip_bytes roots, uint64_t timeout,
    uintptr_t handle, bigip_tls_serving_receipt **out, bigip_error **error);

/* Calls one estate lookup with a Go-owned association resolver handle. */
bigip_result bigip_go_workload_associations(const bigip_estate *estate, const bigip_association_lookup *lookup,
    uintptr_t handle, const bigip_call *call, bigip_association_report **report, bigip_error **error);

/* Streams a UCS through synchronous Go staging callbacks. */
bigip_result bigip_go_download_encrypted_ucs(const bigip_device *device,
    const bigip_encrypted_ucs_request *request, uint64_t max_bytes, uintptr_t handle,
    const bigip_call *call, bigip_ucs_receipt **receipt, bigip_error **error);
#endif
