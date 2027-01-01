// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The types of the generated classes. `tsc` checks this file, and `node` runs it.

import { Adaptor, Connection, FixtureDevice, RestDriver, SecretToken, type Key, type View } from "bigip-control";
import * as sync from "bigip-control/sync";
import type * as apm from "bigip-control/model/apm";
import * as ltm from "bigip-control/model/ltm";
import type * as net from "bigip-control/model/net";
import type * as sys from "bigip-control/model/sys";

function check(condition: boolean, message: string): void {
  if (!condition) throw new Error(message);
}

const POOL = "/P/checkout";
const WEB1 = "/P/web1:8443";

const lab = FixtureDevice.withPool(POOL, [[WEB1, 2]]);
{
  await using adaptor = await Adaptor.open({ "east-a": new RestDriver(Connection.fixture(lab)) });
  const device = adaptor.device("east-a");
  const key: Key<"ltm/pool"> = ltm.Pool.keyOf(device, POOL);
  const view = await device.load({ keys: [key] });
  const pool: ltm.Pool | undefined = view.get(ltm.Pool, key);
  if (pool === undefined) throw new Error("no pool");
  const member: ltm.PoolMember | undefined = pool.members.get(WEB1);
  const ratio: number | null | undefined = member?.ratio;
  const all: Map<string, ltm.Pool> = view.all(ltm.Pool);
  const kind: "ltm/pool" = pool.kind;
  check(pool.loadBalancingMode === "round-robin" && ratio === 2 && all.size === 1 && kind === "ltm/pool", "typed reads");

  const tx = device.transaction();
  const edit = new ltm.PoolEdit(tx, key);
  edit.members.get(WEB1).set({ ratio: 6n });
  // The fixture device writes only members, so a pool field goes in a transaction without a commit.
  new ltm.PoolEdit(device.transaction(), key).set({ description: "checkout", allowNat: true }).clear("description");
  check((await tx.commit()).committed && lab.ratio(POOL, WEB1) === 6n, "typed edits");

  // Each function has a line that must not compile, and no function runs.
  void [
    // @ts-expect-error a kind that the catalogue does not have
    () => device.key("ltm/pol", POOL),
    // @ts-expect-error a kind that the catalogue does not have
    () => device.load({ kind: "ltm/pol" }),
    // @ts-expect-error a read class has no setter
    () => { pool.loadBalancingMode = "ratio-member"; },
    // @ts-expect-error a field that the catalogue does not have
    () => pool.loadBalancingMod,
    // @ts-expect-error the key of another kind
    () => new ltm.VirtualEdit(tx, key),
    // @ts-expect-error the key of another kind
    () => view.get(ltm.Virtual, key),
    // @ts-expect-error a typed read takes the class
    () => view.get(key),
    // @ts-expect-error null is not a value: clear the field
    () => edit.set({ description: null }),
    // @ts-expect-error a ratio is a number
    () => edit.members.get(WEB1).set({ ratio: "5" }),
    // @ts-expect-error a field that the catalogue does not have
    () => edit.set({ descripton: "typo" }),
    // @ts-expect-error a field that the catalogue does not have
    () => edit.clear("descripton"),
    // @ts-expect-error a word that BIG-IP does not have
    () => edit.set({ minUpMembersAction: "explode" }),
    // @ts-expect-error a field that only the device sets
    () => new ltm.VirtualEdit(tx, ltm.Virtual.keyOf(device, "/P/web")).set({ fwActive: true }),
    // @ts-expect-error a link to an object of another kind
    () => new ltm.VirtualEdit(tx, ltm.Virtual.keyOf(device, "/P/web")).set({ defaultPool: ltm.Virtual.keyOf(device, "/P/web") }),
    // @ts-expect-error a secret goes to the driver as a token, and never as text
    () => new ltm.ProfileClientSslEdit(tx, device.key("ltm/profile/client-ssl", "/P/tls")).set({ passphrase: "text" }),
  ];
}

{
  const syncLab = sync.FixtureDevice.withPool(POOL, [[WEB1, 2]]);
  using adaptor = sync.Adaptor.open({ "east-a": new sync.RestDriver(sync.Connection.fixture(syncLab)) });
  const device = adaptor.device("east-a");
  const key = ltm.Pool.keyOf(device, POOL);
  const pool = device.load({ keys: [key] }).get(ltm.Pool, key);
  const tx = device.transaction();
  new ltm.PoolEdit(tx, key).members.get(WEB1).set({ ratio: 3 });
  check(pool?.members.get(WEB1)?.ratio === 2 && tx.commit().committed, "the sync entry");
}

/** Each link has the type of its target, so an editor shows the full path. This function only compiles. */
export function linked(view: View, server: ltm.Virtual, other: ltm.ProfileClientSsl) {
  for (const profile of server.profiles) {
    // `kind` tells which profile it is.
    if (profile.kind === "ltm/profile/client-ssl") {
      for (const entry of profile.certKeyChain.values()) {
        const certificate: sys.FileSslCert | null = entry.cert;
        const key: sys.FileSslKey | null = entry.key;
        const owner: ltm.ProfileClientSsl = entry.parent;
        const serial: string | null | undefined = certificate?.serialNumber;
        const end: Date | null | undefined = certificate?.notAfter;
        const isPair: boolean | null = certificate && key && certificate.matches(key);
        void [owner, serial, end, isPair];
        // @ts-expect-error a certificate matches a key, and no other object
        void (() => certificate?.matches(certificate));
      }
    }
  }
  const pool: ltm.Pool | null = server.defaultPool;
  const translation: ltm.Snatpool | "automap" | null = server.snat;
  const vlans: (net.Vlan | net.VlanGroup | net.TunnelsTunnel)[] = [...server.vlans];
  const tls: ltm.ProfileClientSsl[] = [...server.profiles.of(ltm.ProfileClientSsl)];
  const context: string | null | undefined = server.links.profiles.get("/Common/tcp")?.context;
  const monitors: ltm.MonitorTcp[] = pool?.monitor ? [...pool.monitor.monitors.of(ltm.MonitorTcp)] : [];
  // The type names the known words of an open set, and accepts each other text.
  const known: Extract<ltm.Virtual["mask"], string> = "any" satisfies Extract<ltm.Virtual["mask"], "any">;
  void ((edit: ltm.VirtualEdit) => edit.set({ mask: "255.255.255.0" }).set({ mask: "any" }));
  // @ts-expect-error a virtual server has no link to a pool in its profiles
  void (() => server.profiles.of(ltm.Pool));
  void [view, other, translation, vlans, tls, context, monitors, known, new SecretToken("shop-v1")];
}

function ranges(variable: import("bigip-control/model/sys").Db) {
  const range = variable.permits;
  if (range.type === "words") range.words satisfies readonly string[];
  if (range.type === "integer") range.max satisfies number | bigint | null;
  // @ts-expect-error A range of ports has no words.
  if (range.type === "ports") range.words;
  if (typeof variable.typedValue === "boolean") variable.typedValue satisfies boolean;
}
void ranges;

/** Each nested block has its class, and its fields have types. This function only compiles. */
export function nested(profile: ltm.ProfileHttp, resolver: net.DnsResolver, item: apm.PolicyPolicyItem) {
  const proxy: ltm.ProfileHttpExplicitProxy | null = profile.explicitProxy;
  const tunnel: net.TunnelsTunnel | null | undefined = proxy?.tunnelName;
  const owner: ltm.ProfileHttp | undefined = proxy?.parent;
  const zones: ReadonlyMap<string, net.DnsResolverForwardZone> = resolver.forwardZones;
  const rules: readonly apm.PolicyPolicyItemRule[] = item.rules;
  void [tunnel, owner, zones, rules];
  // @ts-expect-error a block is only for reading
  void ((edit: ltm.ProfileHttpEdit) => edit.set({ explicitProxy: "{ }" }));
}
