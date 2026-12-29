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

/* Calls one estate lookup with a Go-owned association resolver handle. */
bigip_result bigip_go_workload_associations(const bigip_estate *estate, const bigip_association_lookup *lookup,
    uintptr_t handle, const bigip_call *call, bigip_association_report **report, bigip_error **error);

#endif
