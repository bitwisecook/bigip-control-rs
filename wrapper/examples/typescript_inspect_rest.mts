// SPDX-License-Identifier: MIT

import { createClient, RestDriver, type Route, type RestResponse } from "../js/index.mjs";

const [verb, template, ...arguments_] = process.argv.slice(2);
if (!template || !["GET", "HEAD", "OPTIONS"].includes(verb)) {
  throw new Error("usage: typescript_inspect_rest.mts GET|HEAD|OPTIONS TEMPLATE [KEY ...] [-- NAME=VALUE ...]");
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

const { BIGIP_HOST: host, BIGIP_USERNAME: username, BIGIP_PASSWORD: password,
  BIGIP_REST_PORT: port, BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (!host || !username || password === undefined) {
  throw new Error("Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD");
}
const driver = new RestDriver({
  host, username, password, port: Number(port ?? 443),
  verifyTLS: !(host === "127.0.0.1" && insecure === "1"),
});
const route: Route = createClient().adaptor({ authority: host, driver }).route(template, ...keys);
const query = Object.fromEntries(pairs);
const response: RestResponse = verb === "GET" ? route.get(query) : verb === "HEAD" ? route.head(query) : route.options(query);

process.stdout.write(`HTTP ${response.status}\n`);
for (const [name, value] of response.headerEntries) process.stdout.write(`${name}: ${value}\n`);
process.stdout.write("\n");
process.stdout.write(response.body);
