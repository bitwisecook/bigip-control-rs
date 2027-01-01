// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.document

import io.github.bitwisecook.bigip.document.Block
import io.github.bitwisecook.bigip.document.Blocks
import io.github.bitwisecook.bigip.document.DeviceLink
import io.github.bitwisecook.bigip.document.Document
import io.github.bitwisecook.bigip.document.Finding
import io.github.bitwisecook.bigip.document.Node
import io.github.bitwisecook.bigip.document.Reference

/*
 * Kotlin uses the Java classes of `io.github.bitwisecook.bigip.document`. The packages below this
 * one, such as `io.github.bitwisecook.bigip.kotlin.document.as3`, are generated: a `val` for each
 * property of a block. A property that is not there gives its default, or null.
 */

/** The engine, such as `as3`. */
val Document<*>.engine: String get() = engine()

/** The version of the engine that the types are from. */
val Document<*>.version: String get() = version()

/** What does not follow the types. */
val Document<*>.findings: List<Finding> get() = findings()

/** The whole document. */
val <R : Any> Document<R>.root: R get() = root()

/** The JSON of the document, with its secrets. */
val Document<*>.json: String get() = json()

/** Each block of one class, at any depth. */
inline fun <reified T : Block> Document<*>.all(): List<T> = all(T::class.java)

/** The block at a JSON pointer, such as `/web/app/pool`, or null. */
operator fun Document<*>.get(pointer: String): Block? = at(pointer).orElse(null)

/** The objects of one class. */
inline fun <reified T : Block> Blocks<*>.ofType(): Blocks<T> = of(T::class.java)

/** The place: the path, the JSON and the users of the block. */
val Block.node: Node get() = node()

/** The JSON pointer of the block. */
val Node.path: String get() = path()

/** The name that the document gives to the block. */
val Node.name: String get() = name()

/** The class of the engine, such as `Monitor:http`, or null if the types do not have it. */
val Node.type: String? get() = type().orElse(null)

/** The block that has this one, or null for the whole document. */
val Node.parent: Block? get() = parent().orElse(null)

/** Each link of the document that leads to the block. */
val Node.usedBy: List<Node.User> get() = usedBy()

/** The names in the document that the class does not have. */
val Node.unknownProperties: List<String> get() = unknownProperties()

/** The JSON of the block, with its secrets. */
val Node.json: String get() = json()

/** The block at the end of the link, or null if it leads to an object of the device or to a word. */
val <T : Block> Reference<T>.blockOrNull: T? get() = (this as? Reference.To<T>)?.block()

/** The object of the device at the end of the link, or null. */
val Reference<*>.deviceLink: DeviceLink? get() = (this as? Reference.Device<*>)?.link()
