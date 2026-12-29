// SPDX-License-Identifier: MIT

// Read virtual servers with iControl REST, and show the methods that each route permits.
//
// The program uses a driver without an adaptor, so it gets the answers as the device sends them.
// It changes nothing. It needs BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD in the environment.
//
//     node rest.mts /Common/checkout

import { Connection, RestDriver } from "bigip-control";

const { BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD, BIGIP_CA_FILE } = process.env;
if (!BIGIP_HOST || !BIGIP_USERNAME || !BIGIP_PASSWORD) {
  throw new Error("Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD");
}

// Connect with HTTPS. If your own authority signed the TLS certificate of the device, BIGIP_CA_FILE names it.
// The driver asks for the password at each login, and it does not keep it.
const driver = new RestDriver(Connection.https(BIGIP_HOST, BIGIP_USERNAME, { caFile: BIGIP_CA_FILE }));
const options = { credentials: () => BIGIP_PASSWORD };

// Make two routes: the collection of virtual servers, and one virtual server.
// The route puts the name into the URL. Give the name as BIG-IP shows it, without an escape.
const path = "/mgmt/tm/ltm/virtual";
const collection = driver.route(path);
const instance = driver.route(path + "/{resource-id}", process.argv[2] ?? "/Common/checkout");

// Read one page of the collection with only four properties, and then the full object.
// An answer has the status, the headers and the body of HTTP. A status such as 404 is an answer, not an error.
const results = [
  await collection.get({ $select: "name,partition,destination,pool", $top: 10 }, options),
  await instance.get({}, options),
];
for (const response of results) console.log(response.status, response.text());

// Ask the device which methods each route permits.
for (const route of [collection, instance]) {
  const response = await route.options({}, options);
  console.log(response.status, response.headers.get("allow"));
}
