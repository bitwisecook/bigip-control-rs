// SPDX-License-Identifier: MIT

// Reads a virtual server and each object that it uses with tmsh, over SSH or the REST utility.

import {
  Adaptor, Connection, Endpoint, MonitorPolicy, Providers, TmshDriver, type Key, type ObservedObject, type View,
} from "../../index.mjs";
import { MonitorTcp, Pool, Virtual, type PoolMembers } from "../../model/ltm.mjs";

declare const process: { argv: string[]; env: Record<string, string | undefined> };

const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password } = process.env;
if (!host || !account || password === undefined) {
  throw new Error("Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD");
}

function shell(host: string, account: string): Connection {
  const { env } = process;
  if (env.BIGIP_TMSH_TRANSPORT !== "rest") {
    return Connection.ssh(`${host}:${env.BIGIP_SSH_PORT ?? 22}`, account, env.BIGIP_KNOWN_HOSTS ?? "");
  }
  return Connection.shellOverRest(Connection.https(`${host}:${env.BIGIP_REST_PORT ?? 443}`, account, {
    verifyTls: !(host === "127.0.0.1" && env.BIGIP_REST_TEST_INSECURE === "1"),
    caFile: env.BIGIP_CA_FILE,
  }));
}

function present(view: View, key: Key): ObservedObject {
  const found = view.get(key);
  if (found?.presence !== "present") throw new Error(`${key} is ${found?.presence}`);
  return found;
}

function source(rule: ObservedObject): string | null {
  const code = rule.field("code");
  return code.state === "known" && code.value.type === "text" ? code.value.value : null;
}

function memberFields(name: string, member: PoolMembers) {
  return {
    name, address: member.address ?? member.node?.split("/").at(-1) ?? null, port: Number(/\d+$/.exec(name)?.[0]),
  };
}

const providers = Providers.inMemory().credentials(() => password);
const adaptor = await Adaptor.open({ site: new TmshDriver(shell(host, account)) }, { providers });
const device = adaptor.device("site");
const key = Virtual.keyOf(device, process.argv[2] ?? "/Common/checkout");
const virtual = new Virtual(present(await device.load({ keys: [key] }), key));
const destination = Endpoint.parse(virtual.destination ?? "");

// One load reads the pool and the iRules, by name.
const rules = (virtual.rules ?? []).map(name => device.key("ltm/rule", name));
const poolKey = virtual.defaultPool === null ? null : Pool.keyOf(device, virtual.defaultPool);
const keys = poolKey === null ? rules : [...rules, poolKey];
const used = keys.length === 0 ? null : await device.load({ keys });
const pool = poolKey === null || used === null ? null : new Pool(present(used, poolKey));
const policy = pool?.monitor == null ? null : MonitorPolicy.parse(pool.monitor);
// This program knows that its monitors are TCP monitors. A monitor name does not tell its kind.
const monitors = (policy?.monitors ?? []).map(path => MonitorTcp.keyOf(device, String(path)));
const timing = monitors.length === 0 ? [] : [...MonitorTcp.allIn(await device.load({ keys: monitors })).values()];

console.log(JSON.stringify({
  destination: { address: destination.address, routeDomain: destination.routeDomain, port: destination.port },
  rules: used === null ? [] : rules.map(rule => ({ path: rule.name, source: source(present(used, rule)) })),
  pool: pool && {
    path: pool.name,
    members: [...pool.members].map(([name, member]) => memberFields(name, member)),
    monitorMode: policy?.mode ?? null,
    monitors: timing.map(monitor => ({
      path: monitor.name, type: "tcp", interval: Number(monitor.interval), timeout: Number(monitor.timeout),
    })),
  },
}));
await adaptor.close();
