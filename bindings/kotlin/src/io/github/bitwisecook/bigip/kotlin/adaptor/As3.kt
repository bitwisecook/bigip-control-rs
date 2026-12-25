// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.kotlin.adaptor

import io.github.bitwisecook.bigip.adaptor.TemporaryFile
import io.github.bitwisecook.bigip.adaptor.TenantReview

/** The key of the stored declaration, or null if AS3 has none. */
val TenantReview.storedKey: String? get() = lockKey().orElse(null)

/** Why the file stays, or null for a file that was removed. */
val TemporaryFile.reason: TemporaryFile.Reason? get() = reason().orElse(null)
