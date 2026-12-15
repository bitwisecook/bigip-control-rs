// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/**
 * Offline BIG-IP planning and profiler requests through {@link io.github.bitwisecook.bigip.Client}.
 * Use {@link io.github.bitwisecook.bigip.Endpoint#parse(String)} for typed destinations,
 * {@link io.github.bitwisecook.bigip.Archive} for saved configuration, and
 * bigip-control-bridge on PATH for versioned requests.
 *
 * <pre>{@code
 * var client = new io.github.bitwisecook.bigip.Client("bigip-control-bridge");
 * var response = client.invoke(
 *     "{\"version\":1,\"operation\":\"monitor_policy\",\"input\":\"/Common/tcp\"}");
 * }</pre>
 *
 * Supply a request from the application's JSON library. The response uses
 * the versioned result or error envelope. Transport failures are checked
 * exceptions.
 */
package io.github.bitwisecook.bigip;
