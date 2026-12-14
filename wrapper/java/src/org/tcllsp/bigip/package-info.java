// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/**
 * Offline BIG-IP planning and profiler requests through {@link org.tcllsp.bigip.Client}.
 * Compile with the JDK and put bigip-control-bridge on PATH. Generate the manual with
 * {@code javadoc -d api src/org/tcllsp/bigip/*.java}.
 *
 * <pre>{@code
 * var client = new org.tcllsp.bigip.Client("bigip-control-bridge");
 * var response = client.invoke(
 *     "{\"version\":1,\"operation\":\"monitor_policy\",\"input\":\"/Common/tcp\"}");
 * }</pre>
 *
 * Supply a request from the application's JSON library. The response uses
 * the versioned result or error envelope. Transport failures are checked
 * exceptions.
 */
package org.tcllsp.bigip;
