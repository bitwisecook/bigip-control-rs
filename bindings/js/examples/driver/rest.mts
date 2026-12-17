// SPDX-License-Identifier: MIT

import { createClient, RestDriver, type Route, type RestResponse } from "../../index.mjs";

declare const process: { env: Record<string, string | undefined>; argv: string[] };

const { BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD } = process.env;
if (!BIGIP_HOST || !BIGIP_USERNAME || !BIGIP_PASSWORD) {
  throw new Error("Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD");
}
const driver = new RestDriver({ host: BIGIP_HOST, username: BIGIP_USERNAME, password: BIGIP_PASSWORD });
const appliance = createClient().adaptor({ authority: BIGIP_HOST, driver });
const path = "/mgmt/tm/ltm/virtual";
const collection: Route = appliance.route(path);
const instance: Route = appliance.route(path + "/{resource-id}", process.argv[2] ?? "/Common/checkout");

const results: RestResponse[] = [
  collection.get({ $select: "name,partition,destination,pool", $top: 10 }),
  instance.get(),
];
for (const response of results) {
  console.log(response.status, response.text());
}
for (const route of [collection, instance]) {
  const response = route.options();
  console.log(response.status, response.headers.get("allow"));
}
