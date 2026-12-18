/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#ifndef BIGIP_GO_FRONT_H
#define BIGIP_GO_FRONT_H

#include "bigip.h"

/* Makes a driver that calls the Go driver with this handle. The release deletes the handle. */
const bigip_rest_driver *bigip_go_front_driver(uintptr_t handle);
/* Makes a resolver that calls the Go resolver with this handle. The release deletes the handle. */
const bigip_secret_resolver *bigip_go_front_resolver(uintptr_t handle);

#endif
