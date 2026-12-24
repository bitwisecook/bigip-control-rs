// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The core takes each form that the types of a workload document have.

import test from "node:test";
import assert from "node:assert/strict";
import { Draft, InvalidError, SecretToken, defineWorkload } from "bigip-control";
import * as declarativeApi from "bigip-control/document/declarativeApi";
import { skip, fixture, open } from "../adaptor/lab.mjs";

const header = { version: 1, application: "shop", owner: "payments" };
const placement = { edge: "east-a" };
const component = (kind, name, more) => ({ kind, role: "edge", name: `/Common/${name}`, ...more });

const components = {
  listener: component("ltm/virtual", "shop-{site}", {
    for_each: ["site"],
    spec: {
      destination: "192.0.2.10:443", "vlans-enabled": true, "auto-lasthop": "default", description: { dimension: "site" },
      "connection-limit": 10, snat: "automap", mirror: null, rules: [{ ref: "redirect" }, "/Common/_sys_https_redirect"],
      profiles: { "/Common/http": {}, "/Common/clientssl": { context: "clientside" }, "/Common/tcp": null },
      unlisted: "preserve",
    },
    uses: { "default-pool": "service", profiles: "tls", policies: ["routing"] },
    bridges: [{
      to: "protection", through: "ltm/policy/rules", name: "/Common/other-{site}", entry: "waf", management: "managed",
      spec: { ordinal: 1, conditions: ["http-uri path starts-with values { /shop }"] },
    }],
  }),
  service: component("ltm/pool", "pool", {
    spec: {
      "load-balancing-mode": "ratio-member", "min-up-members": 2, monitor: [{ ref: "health" }, "/Common/http"],
      members: { "/Common/app:443": { address: "192.0.2.11", ratio: 3, monitor: "none" } },
    },
  }),
  health: component("ltm/monitor/http", "health", { spec: { interval: 5 } }),
  redirect: component("ltm/rule", "redirect", { spec: { code: "when HTTP_REQUEST {}" } }),
  tls: component("ltm/profile/client-ssl", "tls", {
    spec: { passphrase: new SecretToken("tls"), "defaults-from": "/Common/clientssl" },
  }),
  routing: component("ltm/policy", "routing", {
    spec: {
      strategy: "/Common/first-match",
      rules: {
        api: {
          ordinal: 1,
          conditions: [{ "http-host": { host: true, values: ["api.example.net"] } }],
          actions: [{ forward: { select: true, pool: { ref: "service" } } }],
        },
        rest: { ordinal: 2, actions: ["http-reply redirect location https://www.example.net/"] },
      },
    },
  }),
  names: component("ltm/data-group/internal", "names", { spec: { type: "string", records: { a: null, b: 1 } } }),
  egress: component("ltm/snatpool", "egress", { spec: { members: ["192.0.2.9", "/Common/192.0.2.8"] } }),
  protection: { kind: "asm/policy", management: "borrowed", name: "/Common/waf" },
  target: component("ltm/virtual", "target", { spec: { destination: "192.0.2.20:443" } }),
  answers: component("gtm/pool/a", "answers", {
    spec: { "load-balancing-mode": "round-robin" },
    bridges: [{
      to: "target", through: "gtm/server/virtual-servers", name: "/Common/dns", management: "managed",
      spec: { destination: "192.0.2.20:443" }, member: { ratio: 2 },
    }],
  }),
  site: component("gtm/wideip/a", "www.example.net", { uses: { pools: ["answers"] } }),
  server: component("gtm/server", "edge", {
    spec: {
      devices: { "edge-1": { addresses: ["192.0.2.1"] } },
      "virtual-servers": { shop: { destination: "192.0.2.10:443" } },
    },
  }),
};

test("the core takes each form of the types", { skip }, async () => {
  const adaptor = await open(fixture());
  const { workloads } = adaptor.device("east-a");
  const native = more => workloads.native(
    defineWorkload({ ...header, dimensions: { site: { values: ["a", "b"] } }, components: { ...components, ...more } }),
    { placement, requestId: "a" });
  await native({}).close();
  const refused = (more, message) =>
    assert.throws(() => native(more), error => error instanceof InvalidError && message.test(error.message));
  refused({ x: component("ltm/virtual", "x", { uses: { "default-pool": "health" } }) }, /wrong kind for default-pool/);
  refused({ x: component("ltm/virtual", "x", { spec: { rules: ["redirect"] } }) }, /full paths/);
  refused({ x: component("net/vlan", "x") }, /must borrow/);
  refused({ x: component("ltm/virtual", "x", { spec: { destinaton: "a" } }) }, /destinaton/);
  await adaptor.close();
});

test("a parsed document of the Declarative API gives a draft", { skip }, async () => {
  const adaptor = await open(fixture());
  const { workloads } = adaptor.device("east-a");
  const json = { partition: "Shop", name: "web", resources: [] };
  const document = declarativeApi.parse(json);
  const options = { owner: "payments", requestId: "a" };
  const stored = [json, JSON.stringify(json), document, document.root].map(form => {
    const draft = workloads.declared(form, options);
    assert.ok(draft instanceof Draft);
    return JSON.stringify(draft.stored());
  });
  assert.equal(new Set(stored).size, 1);
  await adaptor.close();
});
