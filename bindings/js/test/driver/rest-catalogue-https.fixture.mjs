// SPDX-License-Identifier: MIT

import { readFileSync } from "node:fs";
import { createClient, RestDriver } from "../../index.mjs";

const driver = new RestDriver({
  host: "127.0.0.1", username: "reader", password: "fixture",
  port: Number(process.env.BIGIP_REST_FIXTURE_PORT), verifyTLS: false,
});
const adaptor = createClient().adaptor({ authority: "fixture", driver });
const request = {
  GET: (route, query) => route.get(query),
  HEAD: (route, query) => route.head(query),
  OPTIONS: (route, query) => route.options(query),
};

for (const line of readFileSync(0, "utf8").trimEnd().split("\n")) {
  const [probe, method, template, ...parameters] = line.split("\t");
  const route = adaptor.route(template, ...parameters);
  const query = new URLSearchParams({ $select: "fullPath,generation", name: "a & b", probe });
  const reply = request[method](route, query);
  const headers = reply.headerEntries.filter(([key]) => key === "x-fixture").map(([, value]) => value);
  const head = method === "HEAD";
  const expected = head ? [] : [32, 0, 255, 10];
  if (reply.status !== (head ? 403 : 200) || headers.join(" ") !== "first second" ||
      reply.body.length !== expected.length || !reply.body.every((byte, index) => byte === expected[index])) {
    throw new Error(`${method} ${template}: unexpected response`);
  }
  console.log(probe);
}
