// SPDX-License-Identifier: MIT

// Reads a virtual server with its pool, monitors and iRules from an archive.

import { Adaptor, ArchiveDriver, Connection, MonitorPolicy, type Field, type ObservedObject } from "bigip-control";
import { PoolA, WideipA } from "bigip-control/model/gtm";
import { Pool, Virtual } from "bigip-control/model/ltm";

declare const process: { argv: string[] };

const [format, path, folder = "/Tenant/App"] = process.argv.slice(2);
if ((format !== "scf" && format !== "ucs" && format !== "qkview") || !path) {
  throw new Error("usage: archive.mts scf|ucs|qkview PATH [FOLDER]");
}
const adaptor = await Adaptor.open({ archive: new ArchiveDriver(Connection.file(path), { format }) });
const device = adaptor.device("archive");
const view = await device.load({ kind: "ltm/virtual", follow: ["default-pool.monitor", "rules"] });

function object(kind: string, name: string): ObservedObject {
  const found = view.get(device.key(kind, name));
  if (found === undefined) throw new Error(`the view has no ${kind} ${name}`);
  return found;
}

function text(field: Field): string {
  if (field.state !== "known" || field.value.type === "list") throw new Error(`${field.name} is ${field.state}`);
  return String(field.value.value);
}

// The pools of a wide IP, or the members of a DNS pool.
function partNames(observed: ObservedObject): string[] {
  return [...observed.parts.values()].map(part => part.key.name);
}

const virtual = new Virtual(object("ltm/virtual", `${folder}/checkout`));
console.log(virtual.destination);
if (virtual.defaultPool === null) throw new Error(`${virtual.name} has no default pool`);
const pool = new Pool(object("ltm/pool", virtual.defaultPool));
console.log(pool.name);
for (const name of virtual.rules ?? []) {
  console.log(name);
  console.log(text(object("ltm/rule", name).field("code")));
}
for (const [name, member] of pool.members) console.log(name, member.node);
const policy = MonitorPolicy.parse(pool.monitor ?? "default");
console.log(policy.mode);
const monitors = policy.monitors.map(String);
for (const found of view) {
  // A monitor name does not tell its kind.
  const { kind, name } = found.key;
  if (!kind.startsWith("ltm/monitor/") || !monitors.includes(name)) continue;
  console.log(kind.split("/").at(-1), text(found.field("interval")), text(found.field("timeout")));
}

const wideIps = await device.load({ keys: [device.key("gtm/wideip/a", `${folder}/checkout.example.test`)] });
for (const wideIp of WideipA.allIn(wideIps).values()) {
  console.log(wideIp.key.kind, wideIp.poolLbMode, ...partNames(wideIp.observation));
}
for (const dns of PoolA.allIn(await device.load({ kind: "gtm/pool/a" })).values()) {
  console.log(dns.key.kind, dns.loadBalancingMode, ...partNames(dns.observation));
}

// A QKView can leave data out. Then the field is unread, and `Virtual.rules` throws.
const omitted = object("ltm/virtual", `${folder}/without-rules`).field("rules");
console.log(omitted.state === "unset" ? "no rules" : `rules are ${omitted.state}`);
await adaptor.close();
