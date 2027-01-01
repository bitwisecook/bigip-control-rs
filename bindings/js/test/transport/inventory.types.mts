// SPDX-License-Identifier: MIT

import type { InventoryCursor, InventoryLink, InventoryPage, InventorySearchQuery, RestDriver } from "bigip-control";
import type { RestDriver as SyncRestDriver } from "bigip-control/sync";

const requests = [{ authority: "site", kind: "ltm/pool", partition: "Common" }] as const;

export async function pageFrom(driver: RestDriver, signal: AbortSignal): Promise<InventoryPage> {
  const snapshot = await driver.inventorySnapshot(requests, { signal });
  try {
    const scan = snapshot.scan({ kind: "ltm/pool", fields: [] });
    try {
      const cursor: InventoryCursor | null = scan.page(1).next;
      return scan.page(1, cursor);
    } finally { scan.close(); }
  } finally { snapshot.close(); }
}

export function linkFrom(driver: SyncRestDriver): InventoryLink | undefined {
  const snapshot = driver.inventorySnapshot(requests);
  try {
    const key = snapshot.view().keys()[0];
    return key === undefined ? undefined : snapshot.link(key, "description");
  } finally { snapshot.close(); }
}

export async function refreshFrom(driver: RestDriver, signal: AbortSignal): Promise<bigint | undefined> {
  const set = await driver.inventorySet(requests, { signal });
  try {
    await set.refresh(requests, { signal });
    return set.projection(requests[0]).observations[0]?.revision ?? undefined;
  } finally { set.close(); }
}

export function refreshSync(driver: SyncRestDriver): void {
  const set = driver.inventorySet(requests);
  try {
    return set.refresh(requests, { timeout: 1_000 });
  } finally { set.close(); }
}

export async function searchFor(driver: RestDriver, ip: string): Promise<InventoryPage> {
  const query: InventorySearchQuery = {
    criteria: [{ type: "address", ip, routeDomain: { mode: "exact", id: 42 } }],
  };
  using snapshot = await driver.inventorySnapshot(requests);
  using scan = snapshot.search(query);
  return scan.page(1);
}
