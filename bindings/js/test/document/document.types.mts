// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The types of the documents. The compiler checks this file, and it also runs.

import * as as3 from "bigip-control/document/as3";
import * as onboarding from "bigip-control/document/do";
import * as declarativeApi from "bigip-control/document/declarativeApi";
import * as iapps from "bigip-control/document/iapps";
import type { DeviceLink } from "bigip-control/document";
import type { View } from "bigip-control";
import * as ltm from "bigip-control/model/ltm";
import type * as net from "bigip-control/model/net";
import * as sys from "bigip-control/model/sys";

const declaration = {
  class: "ADC",
  schemaVersion: "3.54.0",
  shop: {
    class: "Tenant",
    web: {
      class: "Application",
      service: { class: "Service_HTTP", virtualAddresses: ["192.0.2.1"], pool: "pool" },
      pool: { class: "Pool", loadBalancingMode: "round-robin", monitors: [{ use: "health" }] },
      health: { class: "Monitor", monitorType: "http", receive: "ok" },
    },
  },
} satisfies as3.AdcJson;

// The JSON gives the type of the root. Text gives the union of all roots.
const root: as3.Adc = as3.parse(declaration).root;
const any: as3.Root = as3.parse(JSON.stringify(declaration)).root;
if (!(any instanceof as3.Adc) || root.objects.size !== 1) throw new Error("the root");

for (const service of as3.parse(declaration).all(as3.ServiceHttp)) {
  const port: number = service.virtualPort as number;
  const pool: as3.Pool | DeviceLink<ltm.Pool> | null = service.pool;
  if (port !== 80 || !(pool instanceof as3.Pool)) throw new Error("the service");
  for (const monitor of pool.monitors ?? []) {
    if (!(monitor instanceof as3.Monitor)) continue;
    const one = monitor as as3.AnyMonitor;
    // The word selects the class.
    if (one.monitorType === "http") {
      const expected: string | null = one.receive;
      if (expected !== "ok") throw new Error("the monitor");
    }
    // @ts-expect-error a monitor of ICMP has no text to receive
    if (one.monitorType === "icmp") void one.receive;
  }
}

/** A block of Declarative Onboarding has the class of its native kind. */
export function native(vlan: onboarding.Vlan, system: onboarding.System, variables: onboarding.DbVariables) {
  vlan.object satisfies net.Vlan;
  system.object satisfies sys.GlobalSettings;
  for (const one of system.nativeObjects) if (one instanceof sys.Db) one.value satisfies string | null;
  for (const one of variables.nativeObjects) one satisfies sys.Db;
  // @ts-expect-error this class has no main object
  void variables.object;
}

/** The object of the device has the class of the link. These functions only compile. */
export function linked(view: View, service: as3.ServiceHttp, self: onboarding.SelfIp) {
  const { pool } = service;
  if (pool && !(pool instanceof as3.Pool)) {
    const found: ltm.Pool = pool.find(view);
    void found.members;
  }
  const address: string = self.address;
  // @ts-expect-error a document cannot change
  self.address = address;
  // @ts-expect-error a property that the class does not have
  void self.adress;
}

const app = declarativeApi.parse({ name: "shop", partition: "Store", resources: [] }).root;
for (const { object } of app.resources) if (object instanceof ltm.Pool) object.members satisfies ReadonlyMap<string, ltm.PoolMember>;
ltm.Virtual.allIn(app.view) satisfies Map<string, ltm.Virtual>;

const shop = { name: "shop", template: "/Common/f5.http" } satisfies iapps.ServiceJson;
const service: iapps.Service = iapps.parse(shop).root;
const template: iapps.Template = iapps.parse({ name: "f5.http" }, iapps.Template).root;
if (service.name !== "shop" || template.name !== "f5.http") throw new Error("the iApp");

const pool = { class: "Pool" } satisfies as3.PoolJson;
void [
  pool,
  // @ts-expect-error a word that AS3 does not have
  { class: "Pool", loadBalancingMode: "round-robbin" } satisfies as3.PoolJson,
  // @ts-expect-error a property that the class does not have
  { class: "Pool", member: [] } satisfies as3.PoolJson,
  // @ts-expect-error a self IP needs its address
  { class: "SelfIp", vlan: "internal" } satisfies onboarding.SelfIpJson,
];
