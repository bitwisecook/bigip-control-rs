// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.util.List;
import java.util.Objects;

/**
 * A bounded projection of one concrete REST collection.
 *
 * @param authority configuration authority label
 * @param kind catalogue kind
 * @param partition exact partition without a leading slash
 * @param fields catalogue fields. Empty reads identity and generation
 * @param pageSize positive row limit per REST exchange, up to 500
 * @param maxRows positive total row budget
 */
public record InventoryRequest(String authority, String kind, String partition, List<String> fields,
                               int pageSize, int maxRows) {
    /** Copies the fields and validates the row limits. */
    public InventoryRequest {
        Objects.requireNonNull(authority, "authority");
        Objects.requireNonNull(kind, "kind");
        Objects.requireNonNull(partition, "partition");
        fields = List.copyOf(fields);
        if (pageSize < 1 || pageSize > 500) throw new IllegalArgumentException("Invalid inventory page size");
        if (maxRows < 1) throw new IllegalArgumentException("Inventory row budget must be positive");
    }
}
