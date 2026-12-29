// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/** A tagged value for typed inventory field comparisons. Integer values are decimal strings. */
export type InventorySearchValue =
  | { readonly type: "text" | "integer" | "address" | "endpoint"; readonly value: string }
  | { readonly type: "flag"; readonly value: boolean }
  | { readonly type: "list"; readonly value: readonly InventorySearchValue[] };

/** A criterion applied to observations on a single pinned revision. */
export type InventorySearchCriterion =
  | { readonly type: "name"; readonly text: string; readonly maxEdits?: number }
  | { readonly type: "field"; readonly field: string; readonly test:
      | { readonly match: "equals"; readonly value: InventorySearchValue }
      | { readonly match: "text-contains" | "opaque-contains"; readonly value: string }
      | { readonly match: "null" | "unset" } }
  | { readonly type: "address"; readonly field?: string; readonly ip: string; readonly routeDomain?:
      | { readonly mode: "any" | "unqualified" }
      | { readonly mode: "exact"; readonly id: number } };

/** Search scope, required criteria and optional output field projection. */
export interface InventorySearchQuery {
  readonly kind?: string;
  readonly partition?: string;
  readonly criteria: readonly InventorySearchCriterion[];
  readonly fields?: readonly string[];
}

/** Encode a search for the shared native protocol. */
export function inventorySearchDocument(query: InventorySearchQuery): string {
  const criteria = query.criteria.map(criterion => {
    switch (criterion.type) {
      case "name": {
        const { maxEdits, ...wire } = criterion;
        return { ...wire, max_edits: maxEdits };
      }
      case "address": {
        const { routeDomain, ...wire } = criterion;
        return { ...wire, route_domain: routeDomain };
      }
      case "field": return criterion;
    }
  });
  return JSON.stringify({ ...query, criteria });
}
