// SPDX-License-Identifier: MIT

import { readFileSync } from "node:fs";
import { Connection, Providers, RestDriver, type Route, type RestResponse } from "../../index.mjs";

const connection = Connection.https(`127.0.0.1:${process.env.BIGIP_REST_FIXTURE_PORT}`, "reader", { verifyTls: false });
const options = { providers: Providers.inMemory().credentials(() => "fixture") };
const driver = new RestDriver(connection);
type Method = "GET" | "HEAD" | "OPTIONS";
const request: Record<Method, (route: Route, query: URLSearchParams) => Promise<RestResponse>> = {
  GET: (route, query) => route.get(query, options),
  HEAD: (route, query) => route.head(query, options),
  OPTIONS: (route, query) => route.options(query, options),
};

for (const line of readFileSync(0, "utf8").trimEnd().split("\n")) {
  const [probe, method, template, ...parameters] = line.split("\t");
  const route = driver.route(template, ...parameters);
  const query = new URLSearchParams({ $select: "fullPath,generation", name: "a & b", probe });
  if (method !== "GET" && method !== "HEAD" && method !== "OPTIONS") throw new Error("invalid fixture method");
  const reply = await request[method](route, query);
  const headers = reply.headerEntries.filter(([key]) => key === "x-fixture").map(([, value]) => value);
  const head = method === "HEAD";
  const expected = head ? [] : [32, 0, 255, 10];
  if (reply.status !== (head ? 403 : 200) || headers.join(" ") !== "first second" ||
      reply.body.length !== expected.length || !reply.body.every((byte, index) => byte === expected[index])) {
    throw new Error(`${method} ${template}: unexpected response`);
  }
  console.log(probe);
}
