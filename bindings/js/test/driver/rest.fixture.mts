// SPDX-License-Identifier: MIT

import { Connection, Providers, RestDriver, type Route, type RestResponse } from "../../index.mjs";

declare const process: { env: Record<string, string | undefined> };

const connection = Connection.https(`127.0.0.1:${process.env.BIGIP_REST_FIXTURE_PORT}`, "reader", { verifyTls: false });
const options = { providers: Providers.inMemory().credentials(() => "fixture") };
const driver = new RestDriver(connection);
const path = "/mgmt/tm/ltm/virtual";
const key = "/Tenant/Apps/checkout";
const queries: Route[] = [driver.route(path), driver.route(path + "/{resource-id}", key)];
const [collection, instance] = queries;

const list: RestResponse = await collection.get({ $select: "name,partition,destination,pool", $top: 10 }, options);
const cookies = list.headerEntries.filter(([name]) => name === "set-cookie").map(([, value]) => value);
if (list.status !== 200 || !list.text().includes('"name": "checkout"') || cookies.join(" ") !== "a=1 b=2") {
  throw new Error("invalid collection GET");
}

const detail: RestResponse = await instance.get({}, options);
if (detail.status !== 200 || !detail.text().includes('"fullPath": "' + key + '"') ||
    !detail.text().startsWith('  {"name": "checkout",') || !detail.text().endsWith("}  ")) {
  throw new Error("invalid instance GET");
}

for (const query of queries) {
  const reply: RestResponse = await query.options({}, options);
  if (reply.status !== 204 || reply.headers.get("allow") !== "GET, OPTIONS" || reply.body.length !== 0) {
    throw new Error("invalid OPTIONS");
  }
}
