// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


/**
 * An object of a kind, or only the name of one: a {@code Pool} and a {@code Ref<Pool>} are both a
 * {@code Named<Pool>}. An edit takes one as the target of a link.
 *
 * @param <T> the class of the object
 */
public interface Named<T extends BigipObject> extends Target {}
