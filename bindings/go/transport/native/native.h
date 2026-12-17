/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "bigip.h"

/* Runs a request with the driver that has the handle of Go. */
char *bigip_go_invoke(uintptr_t handle, const char *request, bool verifies);
