// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.model

import io.github.bitwisecook.bigip.adaptor.Key
import io.github.bitwisecook.bigip.adaptor.Observation
import io.github.bitwisecook.bigip.adaptor.View
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.model.Access
import io.github.bitwisecook.bigip.model.Address
import io.github.bitwisecook.bigip.model.BigipObject
import io.github.bitwisecook.bigip.model.Endpoint
import io.github.bitwisecook.bigip.model.Link
import io.github.bitwisecook.bigip.model.Links
import io.github.bitwisecook.bigip.model.MonitorRule
import io.github.bitwisecook.bigip.model.Ref
import io.github.bitwisecook.bigip.model.Target
import io.github.bitwisecook.bigip.model.TypedObject
import io.github.bitwisecook.bigip.model.Users
import io.github.bitwisecook.bigip.model.Word
import java.util.Optional
import java.util.OptionalLong
import kotlin.time.Instant
import kotlin.time.toKotlinInstant

/*
 * Kotlin uses the generated Java classes of `io.github.bitwisecook.bigip.model`. The packages
 * below this one, such as `io.github.bitwisecook.bigip.kotlin.model.ltm`, are generated: a `val`
 * for each field of a read class, a `var` for each field of an edit class, and
 * `Transaction.edit` for each kind that the library can manage.
 */

/** Returns the object of a class with this name. `NotFoundException` if the device does not have it. */
inline fun <reified T : TypedObject> View.get(name: String): T = get(T::class.java, name)

/** Returns the one object of a class that has no name, such as `SysGlobalSettings`. */
inline fun <reified T : TypedObject> View.get(): T = get(T::class.java)

/** Returns the object of a class with this name, or null if the device does not have it. */
inline fun <reified T : TypedObject> View.find(name: String): T? = find(T::class.java, name).orElse(null)

/** Returns each object of a class. An empty list is a proof that the device has none. */
inline fun <reified T : TypedObject> View.all(): List<T> = all(T::class.java)

/** Returns the name of an object of a class. It needs no view, and the object does not have to exist. */
inline fun <reified T : TypedObject> ref(name: String): Ref<T> = Ref.to(T::class.java, name)

/** The links to objects of one class. */
inline fun <reified T : TypedObject> Links<*>.ofType(): Links<T> = ofType(T::class.java)

/** Each link with its state. It does not follow them. */
val <T : BigipObject> Links<T>.links: List<Link<T>> get() = links()

/** The name of each target. */
val Links<*>.names: List<String> get() = names()

/** The name of the target. */
val Link<*>.name: String get() = name()

/** Why the link gives no object, or null. */
val Link<*>.error: BigipException? get() = error().orElse(null)

/** The key: the kind and the name. */
val Target.ref: Key get() = ref()

/** The kind, such as `ltm/pool`. */
val BigipObject.kind: String get() = kind()

/** What a program can do with the kind. */
val BigipObject.access: Access get() = access()

/** The full name, such as `/Common/web`. */
val BigipObject.name: String get() = name()

/** The view that the object came from. */
val BigipObject.view: View get() = view()

/** The observation that the object reads. */
val BigipObject.observation: Observation get() = observation()

/** The object that this part belongs to, or null if it is not a part. */
val BigipObject.parent: BigipObject? get() = parent().orElse(null)

/** The objects of the view with a link to this one. */
val BigipObject.usedBy: Users get() = usedBy()

/** The object, or the object that owns it if it is a part. */
val Users.User.owner: BigipObject get() = owner()

/** The word of the BIG-IP. */
val Word.text: String get() = text()

/** The port number, or null. */
val Endpoint.portNumber: Int? get() = port().map { it.number() }.orElse(null)

/** The number of the route domain, or null if the text does not have one. */
val Endpoint.routeDomainId: Long? get() = routeDomain().orNull()

/** The number of the route domain, or null if the text does not have one. */
val Address.routeDomainId: Long? get() = routeDomain().orNull()

/** The monitors of the rule. */
val MonitorRule.monitors: Links<BigipObject> get() = monitors()

/** The number of monitors that must succeed, or null if all must. */
val MonitorRule.minimum: Int? get() = minimum().let { if (it.isPresent) it.asInt else null }

internal fun OptionalLong.orNull(): Long? = if (isPresent) asLong else null

internal fun java.util.OptionalDouble.orNull(): Double? = if (isPresent) asDouble else null

internal fun Optional<java.time.Instant>.orNull(): Instant? = map { it.toKotlinInstant() }.orElse(null)

internal const val WRITE_ONLY = "An edit holds only changes. Read the field from the object of the view."

internal fun writeOnly(field: String): Nothing = throw UnsupportedOperationException("$field: $WRITE_ONLY")
