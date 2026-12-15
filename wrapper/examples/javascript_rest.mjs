// SPDX-License-Identifier: MIT

import { createClient, RestDriver } from "../js/index.mjs";

const { BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD } = process.env;
if (!BIGIP_HOST || !BIGIP_USERNAME || !BIGIP_PASSWORD) {
  throw new Error("Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD");
}

const driver = new RestDriver({ host: BIGIP_HOST, username: BIGIP_USERNAME, password: BIGIP_PASSWORD });
const appliance = createClient().adaptor({ authority: BIGIP_HOST, driver });
const path = "/mgmt/tm/ltm/virtual";
const collection = appliance.route(path);
const instance = appliance.route(path + "/{resource-id}", process.argv[2] ?? "/Common/checkout");

for (const response of [
  collection.get({ $select: "name,partition,destination,pool", $top: 10 }),
  instance.get(),
]) {
  console.log(response.status, response.text());
}
for (const route of [collection, instance]) {
  const response = route.options();
  console.log(response.status, response.headers.get("allow"));
}
