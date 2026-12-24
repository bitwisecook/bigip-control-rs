// SPDX-License-Identifier: MIT

// Show a virtual server with its iRules, its pool and its TCP monitors, as one line of JSON.
//
// The program reads a BIG-IP with tmsh, and it changes nothing. It uses SSH, or the REST utility with
// BIGIP_TMSH_TRANSPORT=rest. It needs BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD in the environment, and
// BIGIP_KNOWN_HOSTS for SSH.
//
//     node tmsh.mts /Common/checkout

import { Adaptor, Connection, TmshDriver } from "bigip-control";
import { MonitorTcp, Pool, Rule, Virtual, type PoolMembers } from "bigip-control/model/ltm";

const { env } = process;
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password } = env;
if (!host || !account || password === undefined) {
  throw new Error("Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD");
}

/** The connection that carries the tmsh commands. SSH verifies the key of the device with a known hosts file. */
function shell(host: string, account: string): Connection {
  if (env.BIGIP_TMSH_TRANSPORT !== "rest") {
    return Connection.ssh(`${host}:${env.BIGIP_SSH_PORT ?? 22}`, account, env.BIGIP_KNOWN_HOSTS ?? "");
  }
  return Connection.shellOverRest(Connection.https(`${host}:${env.BIGIP_REST_PORT ?? 443}`, account, {
    verifyTls: !(host === "127.0.0.1" && env.BIGIP_REST_TEST_INSECURE === "1"),
    caFile: env.BIGIP_CA_FILE,
  }));
}

/** The address and the port of a member. If tmsh does not give the address, the name of the node has it. */
function memberFields(name: string, member: PoolMembers) {
  return {
    name, address: member.address ?? member.nodeName?.split("/").at(-1) ?? null,
    port: Number(/\d+$/.exec(name)?.[0]),
  };
}

// Open one device. The library asks for the password only when it logs in.
const adaptor = await Adaptor.open({ site: new TmshDriver(shell(host, account)) }, { credentials: () => password });
const device = adaptor.device("site");

// Load the virtual server by its name. This step runs one tmsh command on the device.
const key = Virtual.keyOf(device, process.argv[2] ?? "/Common/checkout");
const server = Virtual.find(await device.load({ keys: [key] }), key);
if (server?.observation.presence !== "present") throw new Error(`${key} is ${server?.observation.presence}`);
const { destination, defaultPoolName: poolName } = server;

// Load the iRules and the pool, also by their names. These steps run one tmsh command for each object.
// The option "follow" of a load can do this too, but it lists all objects of a kind. That is better for many
// virtual servers. This program needs only one. A load without keys is an error, so do not load an empty list.
const ruleKeys = server.rules.names.map(name => Rule.keyOf(device, name));
const rules = ruleKeys.length === 0 ? null : Rule.allIn(await device.load({ keys: ruleKeys }));
const pool = poolName === null ? undefined
  : Pool.allIn(await device.load({ keys: [Pool.keyOf(device, poolName)] })).get(poolName);

// Load the monitors of the pool. The pool gives the names of its monitors, but not their kinds.
// This program knows that they are TCP monitors.
const policy = pool?.monitor?.policy;
const monitorKeys = policy?.monitors.map(path => MonitorTcp.keyOf(device, String(path))) ?? [];
const monitors = monitorKeys.length === 0 ? []
  : [...MonitorTcp.allIn(await device.load({ keys: monitorKeys })).values()];

// Make plain objects from the parts that this program needs, and show them as JSON.
console.log(JSON.stringify({
  destination: destination && {
    address: destination.address, routeDomain: destination.routeDomain, port: destination.port,
  },
  // Each iRule comes with its source code, in the order in which BIG-IP runs them.
  rules: ruleKeys.map(({ name }) => ({ path: name, source: rules?.get(name)?.definition ?? null })),
  pool: pool === undefined ? null : {
    path: pool.name,
    members: [...pool.members].map(([name, member]) => memberFields(name, member)),
    monitorMode: policy?.mode ?? null,
    monitors: monitors.map(monitor => ({
      path: monitor.name, type: "tcp", interval: monitor.interval, timeout: monitor.timeout,
    })),
  },
}));

// Close the adaptor. The library then ends its session on the device.
await adaptor.close();
