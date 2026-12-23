// SPDX-License-Identifier: MIT

import { Connection, Providers, RestDriver, type RestResponse } from "../../index.mjs";

const [verb, template, ...arguments_] = process.argv.slice(2);
if (!template || (verb !== "GET" && verb !== "HEAD" && verb !== "OPTIONS")) {
  throw new Error("usage: inspect_rest.mts GET|HEAD|OPTIONS TEMPLATE [KEY ...] [-- NAME=VALUE ...]");
}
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
const connection = Connection.https(`${host}:${port}`, account, {
  verifyTls: !(host === "127.0.0.1" && insecure === "1"),
  caFile: process.env.BIGIP_CA_FILE,
});
const providers = Providers.inMemory().credentials(() => password);
const route = new RestDriver(connection).route(template, ...keys);
const query = Object.fromEntries(pairs);
const read = { GET: route.get, HEAD: route.head, OPTIONS: route.options }[verb];
const response: RestResponse = await read.call(route, query, { providers });

process.stdout.write(`HTTP ${response.status}\n`);
for (const [name, value] of response.headerEntries) process.stdout.write(`${name}: ${value}\n`);
process.stdout.write("\n");
process.stdout.write(response.body);
