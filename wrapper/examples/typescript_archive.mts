// SPDX-License-Identifier: MIT

import { ArchiveDriver, createClient, type VirtualServer } from "../js/index.mjs";

declare const process: { argv: string[] };

const [format, path, folder = "/Tenant/App"] = process.argv.slice(2);
if ((format !== "scf" && format !== "ucs" && format !== "qkview") || !path) {
  throw new Error("usage: typescript_archive.mts scf|ucs|qkview path [folder]");
}
const driver = new ArchiveDriver(path, { format });
const appliance = createClient().adaptor({ authority: "snapshot", driver });
const virtual: VirtualServer = appliance.virtualServer(`${folder}/checkout`);
console.log(String(virtual.destination));
const pool = virtual.pool;
if (!pool) throw new Error(`${virtual.path} has no default pool`);
console.log(String(pool.path));
const [rule] = virtual.rules;
console.log(String(rule.path));
console.log(rule.source);
console.log(String(pool.configuredEndpoints[0]));
const [member] = pool.members;
console.log(member.name);
console.log(String(member.endpoint));
console.log(pool.monitorPolicy.mode);
const [monitor] = pool.monitors;
console.log(monitor.type);
console.log(monitor.interval);
console.log(monitor.timeout);
const wideIp = appliance.wideIp(`${folder}/checkout.example.test`);
const [dnsPool] = wideIp.pools;
console.log(String(dnsPool.path));
console.log(wideIp.recordType);
console.log(dnsPool.recordType);
console.log(...dnsPool.memberNames);
const omitted = appliance.virtualServer(`${folder}/without-rules`);
console.log(omitted.observe("rule_paths").observation.state);
