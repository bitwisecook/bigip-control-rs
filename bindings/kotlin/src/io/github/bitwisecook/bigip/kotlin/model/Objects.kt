// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.model

import io.github.bitwisecook.bigip.adaptor.Key
import io.github.bitwisecook.bigip.adaptor.Observation
import io.github.bitwisecook.bigip.model.Access
import io.github.bitwisecook.bigip.model.BigipObject
import io.github.bitwisecook.bigip.model.Edit
import java.util.OptionalLong

/*
 * Kotlin uses the generated Java classes of `io.github.bitwisecook.bigip.model`. The packages
 * below this one, such as `io.github.bitwisecook.bigip.kotlin.model.ltm`, are generated: a `val`
 * for each field of a read class, a `var` for each field of an edit class, and
 * `Transaction.edit` for each kind that the library can manage.
 */

/** The kind, such as `ltm/pool`. */
val BigipObject.kind: String get() = kind()

/** What a program can do with the kind. */
val BigipObject.access: Access get() = access()

/** The key. */
val BigipObject.key: Key get() = key()

/** The full name, such as `/Common/web`. */
val BigipObject.name: String get() = name()

/** The observation that the object reads. */
val BigipObject.observation: Observation get() = observation()

/** The key of the object. For a part, it is the key of the object that owns it. */
val Edit.key: Key get() = key()

internal fun OptionalLong.orNull(): Long? = if (isPresent) asLong else null

/** The getter of a field of an edit: an edit holds only changes. */
internal fun writeOnly(field: String): Nothing =
    throw UnsupportedOperationException("$field: an edit holds only changes; read the field from the view")
