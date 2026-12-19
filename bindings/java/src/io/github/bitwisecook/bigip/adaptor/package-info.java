// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/**
 * The front door, and the readers of a device or a saved configuration.
 *
 * <p>{@link io.github.bitwisecook.bigip.adaptor.Adaptor#open Adaptor.open} takes a driver of
 * {@link io.github.bitwisecook.bigip.driver}, or a list of drivers in order, for each authority. A
 * {@link io.github.bitwisecook.bigip.adaptor.Device} loads a
 * {@link io.github.bitwisecook.bigip.adaptor.View} and gives a
 * {@link io.github.bitwisecook.bigip.adaptor.Transaction}, whose commit gives a durable
 * {@link io.github.bitwisecook.bigip.adaptor.Run} and its
 * {@link io.github.bitwisecook.bigip.adaptor.Outcome}. Its prepare gives a
 * {@link io.github.bitwisecook.bigip.adaptor.Prepared}, which holds the locks until a commit or a
 * stop. Each call that does I/O blocks, and the
 * wait is in Java, so a virtual thread parks. An interrupt ends the wait. Before the admission, it
 * also ends the request. After the admission, the run continues.
 * {@link io.github.bitwisecook.bigip.adaptor.AsyncAdaptor} gives the same calls with a
 * {@link io.github.bitwisecook.bigip.adaptor.BigipFuture}.
 *
 * <p>No method returns null. An absent value is an empty {@link java.util.Optional}. A method takes
 * null only where its documentation says so. Each failure is an unchecked
 * {@link io.github.bitwisecook.bigip.errors.BigipException}.
 *
 * <p>{@link io.github.bitwisecook.bigip.adaptor.ReadSession},
 * {@link io.github.bitwisecook.bigip.adaptor.Archive} and
 * {@link io.github.bitwisecook.bigip.adaptor.Estate} read a device or a saved configuration, and
 * compare an estate with these readers.
 */
package io.github.bitwisecook.bigip.adaptor;
