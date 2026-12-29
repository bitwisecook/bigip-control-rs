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

/* Invokes one Go inspection using the active native TLS connection. */
bigip_result bigip_go_tls_inspect(const char *endpoint, const char *name, uint32_t sni,
    bigip_bytes roots, uint64_t timeout, uintptr_t handle, bigip_tls_handshake **out,
    bigip_error **error);

#endif
