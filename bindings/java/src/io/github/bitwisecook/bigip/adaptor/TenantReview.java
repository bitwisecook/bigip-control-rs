// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import io.github.bitwisecook.bigip.Json;
import io.github.bitwisecook.bigip.model.Word;

/**
 * What a comparison found for one AS3 tenant.
 *
 * @param tenant the tenant, which is also the partition
 * @param version the version of AS3, such as {@code 3.56.0-10}
 * @param lockKey the key of the stored declaration, or empty if AS3 has none
 * @param changes what the request does
 * @param drift how the device differs from the last declaration before the request
 */
public record TenantReview(String tenant, String version, Optional<String> lockKey, List<TenantChange> changes,
                           List<TenantChange> drift) {
    /** Makes sure that no field is null, and copies the lists. */
    public TenantReview {
        Objects.requireNonNull(tenant, "tenant");
        Objects.requireNonNull(version, "version");
        Objects.requireNonNull(lockKey, "lockKey");
        changes = List.copyOf(changes);
        drift = List.copyOf(drift);
    }

    static List<TenantReview> read(String json) {
        return ((List<?>) Json.read(json)).stream().map(tree -> {
            var fields = (Map<?, ?>) tree;
            return new TenantReview((String) fields.get("tenant"), (String) fields.get("version"),
                Optional.ofNullable((String) fields.get("lock_key")), changes(fields.get("changes")),
                changes(fields.get("drift")));
        }).toList();
    }

    private static List<TenantChange> changes(Object tree) {
        return ((List<?>) tree).stream().map(TenantChange::of).toList();
    }

    static <W extends Word> W word(W[] words, String text, W other) {
        for (var word : words) {
            if (word.text().equals(text)) return word;
        }
        return other;
    }
}
