// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/** Types and projections of one exact connection-table sample. */

import { argumentError } from "../adaptor/errors.mjs";
import { frozen } from "../internal.mjs";
import { Endpoint } from "../model/_values.mjs";
import type { ObjectPath } from "../model/_values.mjs";
import type { DeviceIdentity } from "../profile/profile.mjs";

/** Both exact client-side endpoints. Inputs include literal IPs, ports and explicit route domains. */
export interface TCPTuple {
  readonly client: Endpoint;
  readonly listener: Endpoint;
}

/** The reviewed floating group, local CM device and complete peer set. */
export interface TCPOwnerScope {
  readonly group: string | ObjectPath;
  readonly local: string | ObjectPath;
  readonly members: readonly (string | ObjectPath)[];
}

/** Exact virtual server and address paths. An omitted owner selects local-only ownership. */
export interface TCPListenerScope {
  readonly virtualServer: string | ObjectPath;
  readonly virtualAddress: string | ObjectPath;
  readonly owner?: TCPOwnerScope | null;
}

/** One row with independently optional server-side legs. */
export interface TCPConnection {
  readonly clientSide: TCPTuple;
  readonly translatedSource: Endpoint | null;
  readonly origin: Endpoint | null;
}

/** Coverage of the complete query. */
export type TCPMatch =
  | { readonly match: "absent"; readonly count: 0 }
  | { readonly match: "ambiguous"; readonly count: number }
  | { readonly match: "unique"; readonly count: 1; readonly connection: TCPConnection };

/** A sample with exact Unix nanosecond time and owned endpoint evidence. */
export interface TCPSample {
  readonly device: Readonly<DeviceIdentity>;
  readonly query: TCPTuple;
  readonly observedAtUnixNs: bigint;
  readonly result: TCPMatch;
}

export type TCPWireOwner = Readonly<{ group: string; local: string; members: readonly string[] }>;
type WireScope =
  | { kind: "exact" }
  | { kind: "owner"; owner: TCPWireOwner }
  | { kind: "listener"; virtual_server: string; virtual_address: string; owner: TCPWireOwner | null };

type WireEndpoint = Readonly<{ ip: string; route_domain: number; port: number }>;

/** The serialized exact tuple and the native operation to perform. */
export interface TCPWireRequest {
  readonly expected: Readonly<DeviceIdentity>;
  readonly client: WireEndpoint;
  readonly listener: WireEndpoint;
  readonly scope: WireScope;
}

const wireOwner = (scope: TCPOwnerScope): TCPWireOwner => ({
  group: String(scope.group),
  local: String(scope.local),
  members: scope.members.map(String),
});

function wireEndpoint(value: Endpoint): WireEndpoint {
  if (!(value instanceof Endpoint) || value.ip === null || value.folder !== null ||
      value.routeDomain === null || value.port === null || value.port === 0) {
    throw argumentError("the TCP endpoint requires a literal unqualified IP address, port and explicit route domain");
  }
  return { ip: value.ip, route_domain: value.routeDomain, port: value.port };
}

/** @internal */
export function tcpRequest(expected: DeviceIdentity, query: TCPTuple, scope: WireScope): TCPWireRequest {
  return {
    expected: { member: expected.member, version: expected.version, build: expected.build },
    client: wireEndpoint(query.client),
    listener: wireEndpoint(query.listener),
    scope,
  };
}

/** @internal */
export const tcpOwnerScope = (owner: TCPOwnerScope): WireScope => ({ kind: "owner", owner: wireOwner(owner) });

/** @internal */
export const tcpListenerScope = (scope: TCPListenerScope): Extract<WireScope, { kind: "listener" }> => ({
  kind: "listener",
  virtual_server: String(scope.virtualServer),
  virtual_address: String(scope.virtualAddress),
  owner: scope.owner == null ? null : wireOwner(scope.owner),
});

interface RawTuple { readonly client: string; readonly listener: string }
export interface RawTCPSample {
  readonly device: DeviceIdentity;
  readonly query: RawTuple;
  readonly observed_at_unix_ns: string;
  readonly result:
    | Exclude<TCPMatch, { match: "unique" }>
    | { readonly match: "unique"; readonly count: 1; readonly connection: {
      readonly client_side: RawTuple;
      readonly translated_source: string | null;
      readonly origin: string | null;
    } };
}

const tupleOf = (value: RawTuple): TCPTuple => ({
  client: Endpoint.parse(value.client),
  listener: Endpoint.parse(value.listener),
});

/** @internal */
export function tcpSampleOf(raw: RawTCPSample): TCPSample {
  const match = raw.result;
  const result: TCPMatch = match.match === "unique" ? {
    match: match.match,
    count: match.count,
    connection: {
      clientSide: tupleOf(match.connection.client_side),
      translatedSource: match.connection.translated_source === null ? null : Endpoint.parse(match.connection.translated_source),
      origin: match.connection.origin === null ? null : Endpoint.parse(match.connection.origin),
    },
  } : match;
  return frozen({
    device: raw.device, query: tupleOf(raw.query),
    observedAtUnixNs: BigInt(raw.observed_at_unix_ns), result,
  });
}
