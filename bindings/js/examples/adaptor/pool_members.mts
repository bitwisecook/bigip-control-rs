// SPDX-License-Identifier: MIT

// Show the members of a pool, with the address, the route domain and the port of each.
//
// The program reads a BIG-IP with iControl REST, and it changes nothing. It needs BIGIP_HOST, BIGIP_USERNAME and
// BIGIP_PASSWORD in the environment. With --with-monitor, it also shows the rule for the monitors of the pool.
//
//     node pool_members.mts /Common/web --with-monitor

import { isIP } from "node:net";
import { Adaptor, Connection, RestDriver } from "bigip-control";
import { Pool, type PoolMembers } from "bigip-control/model/ltm";

const [path, option, ...extra] = process.argv.slice(2);
if (extra.length !== 0 || (option !== undefined && option !== "--with-monitor")) {
  throw new Error("usage: pool_members QUALIFIED_POOL [--with-monitor]");
}
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (!path || !host || !account || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the qualified pool path");
}

// Connect to the management address with HTTPS, and verify the TLS certificate of the device.
// The verification stops only for the test device of this repository, which has no certificate.
const connection = Connection.https(`${host}:${port}`, account, {
  verifyTls: !(host === "127.0.0.1" && insecure === "1"),
  caFile: process.env.BIGIP_CA_FILE,
});

// Open one device, with the name "site". An adaptor can have many devices.
// The library asks for the password only when it logs in, and it does not keep it.
const adaptor = await Adaptor.open({ site: new RestDriver(connection) }, { credentials: () => password });
const device = adaptor.device("site");

// Load the pool. One load reads the pool together with its members, and the steps after it use the view.
const key = Pool.keyOf(device, path);
const pool = Pool.find(await device.load({ keys: [key] }), key);
if (pool?.observation.presence !== "present") throw new Error(`${path} is ${pool?.observation.presence}`);
if (pool.fieldState("members").state !== "known") throw new Error(`the member list of ${path} is not known`);

/** The address of a member. If the device does not give it, the name of the node has the address. */
function address(member: PoolMembers): string {
  if (member.fieldState("address").state === "known" && member.address !== null) return member.address;
  return member.nodeName?.split("/").at(-1) ?? "";
}

// Show each member in the order of the names. An address such as 192.0.2.10%5 has the route domain 5.
// A member with a host name in place of an address gives only "-".
for (const [name, member] of [...pool.members].sort(([left], [right]) => left < right ? -1 : 1)) {
  const [ip = "", routeDomain = "-"] = address(member).split("%");
  const service = /[:.](\w+)$/.exec(name)?.[1] ?? "-";
  console.log(name, ...(isIP(ip) ? [ip, routeDomain, service] : ["-"]));
}

if (option === "--with-monitor") {
  // Show if all the monitors must succeed, or only a minimum of them. A pool with no rule uses the default.
  const policy = pool.monitor?.policy;
  const mode = policy?.mode ?? "inherit";
  console.log("policy", policy?.minimum == null ? mode : `${mode}:${policy.minimum}`);

  // The revision changes with each change of the pool on the device.
  console.log("revision", String(pool.observation.revision));
  for (const monitor of policy?.monitors ?? []) console.log("monitor", String(monitor));
}

// Close the adaptor. The library then ends its session on the device.
await adaptor.close();
