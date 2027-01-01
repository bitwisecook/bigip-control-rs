// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/**
 * The documents of the engines that extend BIG-IP. Each engine has a package, such as
 * {@code io.github.bitwisecook.bigip.document.as3}, with a class for each block and a class with
 * {@code parse}. No call here does I/O or changes a document.
 *
 * <pre>{@code
 * var declaration = As3Documents.parse(Files.readString(path));
 * for (var service : declaration.all(ServiceHttps.class)) {
 *     if (service.pool().orElse(null) instanceof Reference.To(Pool pool)) {
 *         System.out.println(pool.node() + ", " + pool.loadBalancingMode());
 *     }
 * }
 * }</pre>
 *
 * <p>A property that is not there gives its default, or an empty {@code Optional}. A read throws an
 * {@link io.github.bitwisecook.bigip.errors.InvalidException} for a value of a wrong type, and a
 * {@link io.github.bitwisecook.bigip.errors.NotFoundException} for a link that leads to nothing.
 *
 * <p>A property that can have values of some types gives an {@code Object}: a block, a
 * {@link io.github.bitwisecook.bigip.document.DeviceLink}, a {@link java.util.List}, a
 * {@link java.util.Map}, a {@link io.github.bitwisecook.bigip.model.Network}, an
 * {@link java.time.Instant}, a {@code String}, a {@code Long}, a {@code Double} or a {@code Boolean}. Its
 * documentation names them.
 */
package io.github.bitwisecook.bigip.document;
