// SPDX-License-Identifier: MIT

import { isIP } from "node:net";
import { Adaptor, Connection, MonitorPolicy, Providers, RestDriver } from "../../index.mjs";
import { Pool, type PoolMembers } from "../../model/ltm.mjs";

const [path, option, ...extra] = process.argv.slice(2);
if (extra.length !== 0 || (option !== undefined && option !== "--with-monitor")) {
  throw new Error("usage: pool_members QUALIFIED_POOL [--with-monitor]");
}
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (!path || !host || !account || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the qualified pool path");
}
const connection = Connection.https(`${host}:${port}`, account, {
  verifyTls: !(host === "127.0.0.1" && insecure === "1"),
  caFile: process.env.BIGIP_CA_FILE,
});
const providers = Providers.inMemory().credentials(() => password);
const adaptor = await Adaptor.open({ site: new RestDriver(connection) }, { providers });
const device = adaptor.device("site");

// One load reads the pool with its members.
const key = Pool.keyOf(device, path);
const observed = (await device.load({ keys: [key] })).get(key);
if (observed?.presence !== "present") throw new Error(`${path} is ${observed?.presence}`);
if (observed.field("members").state !== "known") throw new Error(`the member list of ${path} is not known`);

/** The node has the address in its name if the device does not give the address. */
function address(member: PoolMembers): string {
  const field = member.fieldState("address");
  if (field.state === "known" && field.value.type !== "list") return String(field.value.value);
  return member.node?.split("/").at(-1) ?? "";
}

const pool = new Pool(observed);
for (const [name, member] of [...pool.members].sort(([left], [right]) => left < right ? -1 : 1)) {
  const [ip = "", routeDomain = "-"] = address(member).split("%");
  const port = /[:.](\w+)$/.exec(name)?.[1] ?? "-";
  console.log(name, ...(isIP(ip) ? [ip, routeDomain, port] : ["-"]));
}
if (option === "--with-monitor") {
  const { mode, minimum, monitors } = MonitorPolicy.parse(pool.monitor ?? "default");
  console.log("policy", minimum === null ? mode : `${mode}:${minimum}`);
  console.log("revision", String(observed.revision));
  for (const monitor of monitors) console.log("monitor", String(monitor));
}
await adaptor.close();
