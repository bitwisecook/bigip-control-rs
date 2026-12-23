// SPDX-License-Identifier: MIT

import { Connection, Providers, RestDriver, type RestResponse } from "../../index.mjs";

declare const process: { env: Record<string, string | undefined>; argv: string[] };

const { BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD, BIGIP_CA_FILE } = process.env;
if (!BIGIP_HOST || !BIGIP_USERNAME || !BIGIP_PASSWORD) {
  throw new Error("Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD");
}

const driver = new RestDriver(Connection.https(BIGIP_HOST, BIGIP_USERNAME, { caFile: BIGIP_CA_FILE }));
const options = { providers: Providers.inMemory().credentials(() => BIGIP_PASSWORD) };
const path = "/mgmt/tm/ltm/virtual";
const collection = driver.route(path);
const instance = driver.route(path + "/{resource-id}", process.argv[2] ?? "/Common/checkout");

const results: RestResponse[] = [
  await collection.get({ $select: "name,partition,destination,pool", $top: 10 }, options),
  await instance.get({}, options),
];
for (const response of results) console.log(response.status, response.text());
for (const route of [collection, instance]) {
  const response = await route.options({}, options);
  console.log(response.status, response.headers.get("allow"));
}
