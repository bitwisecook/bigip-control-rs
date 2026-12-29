// SPDX-License-Identifier: MIT

// Show a virtual server with its pool, its monitors and its iRules, and two objects of BIG-IP DNS.
//
// The program reads an SCF, a UCS or a QKView. It does not connect to a device, and it changes nothing.
//
//     node archive.mts ucs backup.ucs /Tenant/App

import { Adaptor, ArchiveDriver, Connection, type ObservedObject } from "bigip-control";
import { PoolA, WideipA } from "bigip-control/model/gtm";
import { MonitorTcp, Virtual } from "bigip-control/model/ltm";

const [format, path, folder = "/Tenant/App"] = process.argv.slice(2);
if ((format !== "scf" && format !== "ucs" && format !== "qkview") || !path) {
  throw new Error("usage: archive scf|ucs|qkview PATH [FOLDER]");
}

// Open the archive as a device. A live device uses the same steps after this one.
const adaptor = await Adaptor.open({ archive: new ArchiveDriver(Connection.file(path), { format }) });
const device = adaptor.device("archive");

// Load each virtual server, and follow its links to the pool, the monitors and the iRules.
// Each step after this one uses the view, and does not read the archive.
const view = await device.load({ kind: "ltm/virtual", follow: ["default-pool.monitor", "rules"] });
const server = Virtual.find(view, `${folder}/checkout`);
const pool = server?.defaultPool;
if (!server || !pool) throw new Error(`${folder}/checkout is not in the archive, or it has no pool`);

// Show the address and the port of the virtual server, and its pool.
console.log(String(server.destination));
console.log(pool.name);

// Show each iRule with its source code, in the order in which BIG-IP runs them.
for (const rule of server.rules) {
  console.log(rule.name);
  console.log(rule.definition);
}

// Show each member of the pool, and the node that has its address.
for (const [name, member] of pool.members) console.log(name, member.nodeName);

// Show how many monitors must succeed, then the times of each TCP monitor.
// The kind of a monitor is in its link, because its name does not tell it.
if (pool.monitor !== null) {
  console.log(pool.monitor.policy.mode);
  for (const { interval, timeout } of pool.monitor.monitors.of(MonitorTcp)) console.log("tcp", interval, timeout);
}

/** The name of each part of an object: the pools of a wide IP, or the members of a DNS pool. */
function partNames({ parts }: ObservedObject): string[] {
  return [...parts.values()].map(({ key }) => key.name);
}

// Load one wide IP by its key. BIG-IP DNS has one kind of wide IP for each record type.
const key = WideipA.keyOf(device, `${folder}/checkout.example.test`);
const wideIp = WideipA.find(await device.load({ keys: [key] }), key);
if (wideIp) console.log(wideIp.kind, wideIp.poolLbMode, ...partNames(wideIp.observation));

// Load each DNS pool of A records, and show the virtual servers that it uses.
for (const dns of PoolA.allIn(await device.load({ kind: "gtm/pool/a" })).values()) {
  console.log(dns.kind, dns.loadBalancingMode, ...partNames(dns.observation));
}

// A QKView can leave data out. Then the field is `unread`, which is not the same as a field that is not set.
// Test the state first, because `rules` throws an error for a field that the archive does not have.
const state = Virtual.find(view, `${folder}/without-rules`)?.fieldState("rules").state;
console.log(state === "unset" ? "no rules" : `rules are ${state}`);
await adaptor.close();
