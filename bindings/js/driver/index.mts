// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import "../adaptor/native.mjs";

export { CachedDriver, ListDriver } from "./composition.mjs";
export type { CacheOptions, DriverTree } from "./composition.mjs";

export { RestResponse, Route } from "./rest.mjs";
export type { Query } from "./rest.mjs";
export { TmshWriter } from "./tmsh.mjs";
export type {
  TmshArgument, TmshCommand, TmshEntry, TmshMode, TmshOutput, TmshQuery, TmshVerb, WriterOptions,
} from "./tmsh.mjs";
export { Declaration, DeclaredPlan } from "./declared.mjs";
export type {
  AppliedDeclaration, ApplyFailure, ComparedApplication, DeclarationFailure, DeclaredAction, DeclaredApplicationRead,
  DeclaredApplications, DeclaredBlocker, DeclaredChange, DeclaredCheck, DeclaredComparison, DeclaredFailure,
  DeclaredMember, DeclaredResource, DeclaredUnconfirmed, ObservedApplication, ObservedResource,
} from "./declared.mjs";

export type { InventorySearchCriterion, InventorySearchQuery, InventorySearchValue } from "./inventory-search.mjs";
export { InventoryCursor, InventoryScan, InventorySnapshot } from "./inventory.mjs";
export type { InventoryLink, InventoryLinkReason, InventoryPage, InventoryQuery, InventoryRequest, RestInventory } from "./inventory.mjs";
