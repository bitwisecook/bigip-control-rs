// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { frozen, optionsOf } from "../internal.mjs";
import type { ConnectionReadTime, DeviceIdentity } from "../profile/profile.mjs";
import { native } from "./call.mjs";
import type { Start } from "./call.mjs";
import { argumentError, localError } from "./errors.mjs";
import type { DeviceHandle } from "./host.mjs";

/** Selects a client address, node address or exact member of a fully qualified pool. */
export type PersistenceQuery = {
  /** An IPv4 or IPv6 address. Supply the route domain separately. */
  readonly ip: string;
  readonly routeDomain?: number;
} & (
  | { readonly by: "client" | "node"; readonly pool?: never; readonly port?: never }
  | { readonly by: "poolMember"; readonly pool: string; readonly port: number }
);

/** A complete scoped count from a physically verified BIG-IP member. */
export interface PersistenceCount {
  readonly device: Readonly<DeviceIdentity>;
  readonly query: PersistenceQuery;
  readonly readStartedAt: ConnectionReadTime;
  readonly records: bigint;
}

type WireQuery = { readonly address: { readonly ip: string; readonly route_domain?: number | null } } & (
  | { readonly by: "client" | "node" }
  | { readonly by: "pool_member"; readonly pool: string; readonly port: number }
);

export function persistenceInput(query: PersistenceQuery): string {
  const { by, ip } = optionsOf(query, ["by", "ip", "routeDomain", "pool", "port"], ["by", "ip"]);
  if ((by !== "client" && by !== "node" && by !== "poolMember") || typeof ip !== "string" || !ip) {
    throw argumentError("a persistence query needs a client, node or pool-member selector and an IP address");
  }
  optionsOf(query, by === "poolMember" ? ["by", "ip", "routeDomain", "pool", "port"] : ["by", "ip", "routeDomain"]);
  const { routeDomain } = query;
  if (routeDomain !== undefined && (!Number.isInteger(routeDomain) || routeDomain < 0 || routeDomain > 0xffff_ffff)) {
    throw argumentError("a persistence route domain must be an unsigned 32-bit integer");
  }
  const address = { ip, ...(routeDomain === undefined ? {} : { route_domain: routeDomain }) };
  let wire: WireQuery;
  if (query.by === "poolMember") {
    const { pool, port } = query;
    if (typeof pool !== "string" || !pool || !Number.isInteger(port) || port < 1 || port > 65535) {
      throw argumentError("a persistence member query needs a pool path and a nonzero port");
    }
    wire = { by: "pool_member", address, pool, port };
  } else {
    wire = { by: query.by, address };
  }
  return JSON.stringify(wire);
}

export function persistenceRead(device: DeviceHandle, query: PersistenceQuery): Start<string> {
  const payload = persistenceInput(query);
  return (sync, call) => native().devicePersistenceCount(sync, call, device, payload);
}

interface WireCount {
  readonly device: DeviceIdentity;
  readonly query: WireQuery;
  readonly read_started_at: { readonly secs_since_epoch: number; readonly nanos_since_epoch: number };
  readonly records: bigint;
}

export function persistenceCountOf(json: string): PersistenceCount {
  const fault = () => localError("internal", "bigip.js.persistence-result", "the library returned an incomplete persistence count");
  let raw: WireCount;
  try {
    raw = JSON.parse(json, (key, value: unknown, context?: { source: string }) => {
      if (key !== "records" || typeof value !== "number") return value;
      if (Number.isSafeInteger(value) && value >= 0) return BigInt(value);
      if (context?.source && /^\d+$/.test(context.source)) return BigInt(context.source);
      throw fault();
    }) as WireCount;
  } catch {
    throw fault();
  }
  const secondsSinceEpoch = raw?.read_started_at?.secs_since_epoch;
  const nanoseconds = raw?.read_started_at?.nanos_since_epoch;
  if (typeof raw?.records !== "bigint" || typeof raw.device?.member !== "string" ||
      !raw.query?.address || !Number.isSafeInteger(secondsSinceEpoch) || !Number.isInteger(nanoseconds) ||
      secondsSinceEpoch < 0 || nanoseconds < 0 || nanoseconds >= 1e9) {
    throw fault();
  }
  const { by, address } = raw.query;
  const endpoint = { ip: address.ip, ...(address.route_domain == null ? {} : { routeDomain: address.route_domain }) };
  const query: PersistenceQuery = by === "pool_member"
    ? { ...endpoint, by: "poolMember", pool: raw.query.pool, port: raw.query.port }
    : { ...endpoint, by };
  return frozen({ device: raw.device, query, readStartedAt: { secondsSinceEpoch, nanoseconds }, records: raw.records });
}
