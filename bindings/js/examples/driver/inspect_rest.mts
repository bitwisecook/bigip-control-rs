// SPDX-License-Identifier: MIT

// Send one read to a route of iControl REST, and show the status, the headers and the body of the answer.
//
// The program changes nothing. It needs BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD in the environment.
//
//     node inspect_rest.mts GET '/mgmt/tm/ltm/virtual/{resource-id}' /Common/frontend -- '$select=name'

import { Connection, RestDriver } from "bigip-control";

const [verb, template, ...arguments_] = process.argv.slice(2);
if (!template || (verb !== "GET" && verb !== "HEAD" && verb !== "OPTIONS")) {
  throw new Error("usage: inspect_rest.mts GET|HEAD|OPTIONS TEMPLATE [KEY ...] [-- NAME=VALUE ...]");
}

// The arguments before "--" are the names for the template. The arguments after it are the query.
const separator = arguments_.indexOf("--");
const keys = separator === -1 ? arguments_ : arguments_.slice(0, separator);
const pairs = new Map<string, string>();
for (const argument of separator === -1 ? [] : arguments_.slice(separator + 1)) {
  const offset = argument.indexOf("=");
  const name = argument.slice(0, offset);
  if (offset < 1 || pairs.has(name)) throw new Error("Supply each query argument once as NAME=VALUE");
  pairs.set(name, argument.slice(offset + 1));
}

const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password, BIGIP_REST_PORT: port = "443",
  BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (!host || !account || password === undefined) {
  throw new Error("Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD");
}

// Connect to the management address with HTTPS, and verify the TLS certificate of the device.
// The verification stops only for the test device of this repository, which has no certificate.
const connection = Connection.https(`${host}:${port}`, account, {
  verifyTls: !(host === "127.0.0.1" && insecure === "1"),
  caFile: process.env.BIGIP_CA_FILE,
});

// The driver asks for the password at each login, and it does not keep it.
const settings = { credentials: () => password };

// Make the route. The library compares the names with the template, and encodes them for the URL.
const route = new RestDriver(connection).route(template, ...keys);
const query = Object.fromEntries(pairs);
const read = { GET: route.get, HEAD: route.head, OPTIONS: route.options }[verb];

// Send the read. This is the only step that uses the device.
const response = await read.call(route, query, settings);

// Show the answer as the device sent it. A header can occur more than one time, so the headers are a list of pairs.
process.stdout.write(`HTTP ${response.status}\n`);
for (const [name, value] of response.headerEntries) process.stdout.write(`${name}: ${value}\n`);
process.stdout.write("\n");
process.stdout.write(response.body);
