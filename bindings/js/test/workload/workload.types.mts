// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The types of a workload document: the fields, the links and the entries of each kind. No program runs this file.

import { SecretToken, defineWorkload } from "bigip-control";
import type { Component, ComponentSpec, Device, WorkloadDocument } from "bigip-control";

declare const device: Device, kind: string, path: string;
const header = { version: 1, application: "shop", owner: "payments" } as const;

const shop = defineWorkload({
  ...header,
  packs: { acme: 2 },
  dimensions: { site: { values: ["east", "west"] }, rack: { from: "inventory" } },
  components: {
    listener: {
      kind: "ltm/virtual", role: "edge", name: "/P/shop-{site}", for_each: ["site"],
      spec: {
        destination: "192.0.2.10:443", "vlans-enabled": true, "auto-lasthop": "default", description: { dimension: "site" },
        "connection-limit": { deferred: "limit" }, snat: "automap", mirror: null,
        profiles: { "/Common/http": {}, "/Common/clientssl": { context: "clientside" }, "/Common/tcp": null },
        unlisted: "preserve",
      },
      uses: { "default-pool": "service", rules: ["redirect"], profiles: "tls", policies: ["routing"] },
      bridges: [
        { to: "protection", through: "ltm/policy/rules", name: "/P/other", entry: "waf" },
        {
          to: "protection", through: "ltm/policy/rules", name: "/P/other", entry: "waf", management: "managed",
          spec: { ordinal: 1, conditions: ["http-uri path starts-with values { /shop }"] },
        },
      ],
    },
    service: {
      kind: "ltm/pool", role: "inside", name: path,
      spec: {
        "load-balancing-mode": "ratio-member", "min-up-members": 2, monitor: [{ ref: "health" }],
        members: { "/P/app:443": { address: "192.0.2.11", ratio: 3, monitor: "none" } },
      },
    },
    health: { kind: "ltm/monitor/http", role: "inside", name: "/P/health", spec: { interval: 5 } },
    redirect: { kind: "ltm/rule", role: "edge", name: "/P/redirect", spec: { code: "when HTTP_REQUEST {}" } },
    tls: {
      kind: "ltm/profile/client-ssl", role: "edge", name: "/P/tls",
      spec: { passphrase: new SecretToken("tls"), "defaults-from": "/Common/clientssl" },
    },
    routing: {
      kind: "ltm/policy", role: "edge", name: "/P/routing",
      spec: {
        strategy: "/Common/first-match",
        rules: {
          api: {
            ordinal: 1,
            conditions: [{ "http-host": { host: true, values: ["api.example.net"] } }],
            actions: [{ forward: { select: true, pool: { ref: "service" } } }, { log: { write: true, message: "x" } }],
          },
          rest: { ordinal: 2, actions: ["http-reply redirect location https://www.example.net/"] },
        },
      },
    },
    names: { kind: "ltm/data-group/internal", role: "edge", name: "/P/names", spec: { type: "string", records: { a: null, b: 1 } } },
    egress: { kind: "ltm/snatpool", role: "edge", name: "/P/egress", spec: { members: ["192.0.2.9"] } },
    protection: { kind: "asm/policy", management: "borrowed", name: "/P/waf" },
    vlan: { kind: "net/vlan", management: "borrowed", name: "/Common/internal" },
    answers: {
      kind: "gtm/pool/a", role: "dns", name: "/Common/shop", spec: { "load-balancing-mode": "round-robin" },
      bridges: [{
        to: "listener", through: "gtm/server/virtual-servers", name: "/Common/edge", management: "managed",
        spec: { destination: "192.0.2.10:443" }, member: { ratio: 2 },
      }],
    },
    site: { kind: "gtm/wideip/a", role: "dns", name: "/Common/www.example.net", uses: { pools: ["answers"] } },
    server: {
      kind: "gtm/server", role: "dns", name: "/Common/edge",
      spec: { devices: { "edge-1": { addresses: ["192.0.2.1"] } }, "virtual-servers": { shop: { destination: "192.0.2.10:443" } } },
    },
    web: { kind: "acme/internet-service", spec: { size: 3 } },
    front: { kind: "ltm/virtual", role: "edge", name: "/P/front", uses: { "default-pool": "web.pool" } },
  },
});

// The result keeps the kind, the fields and the roles.
shop.components.service.kind satisfies "ltm/pool";
shop.components.service.spec?.["min-up-members"] satisfies number | object | null | undefined;
shop.components.listener.uses?.["default-pool"] satisfies "service" | `web.${string}` | undefined;
device.workloads.native(shop, { placement: { edge: "a", inside: "a", dns: "b" }, requestId: "a" });
// @ts-expect-error The placement has no authority for `dns`.
device.workloads.native(shop, { placement: { edge: "a", inside: "a" }, requestId: "a" });

const wrong = <T,>(_: T): void => {};
wrong(defineWorkload({ ...header, components: {
  listener: { kind: "ltm/virtual", uses: {
    // @ts-expect-error The link takes a pool, and `health` is a monitor.
    "default-pool": "health" } },
  health: { kind: "ltm/monitor/http" } } }));
wrong(defineWorkload({ ...header, components: { listener: { kind: "ltm/virtual", spec: {
  // @ts-expect-error No component has this name.
  "default-pool": { ref: "servce" } } } } }));
wrong(defineWorkload({ ...header, components: { listener: { kind: "ltm/virtual", spec: {
  // @ts-expect-error A path starts with the partition.
  "default-pool": "service" } }, service: { kind: "ltm/pool" } } }));
wrong(defineWorkload({ ...header, components: { listener: { kind: "ltm/virtual", spec: {
  // @ts-expect-error The kind has no field with this name.
  destinaton: "192.0.2.10:443" } } } }));
wrong(defineWorkload({ ...header, components: { listener: { kind: "ltm/virtual", spec: {
  // @ts-expect-error The field is a boolean.
  "vlans-enabled": "all" } } } }));
wrong(defineWorkload({ ...header, components: { listener: { kind: "ltm/virtual", spec: {
  // @ts-expect-error BIG-IP does not have this word for the field.
  "auto-lasthop": "maybe" } } } }));
wrong(defineWorkload({ ...header, components: { listener: { kind: "ltm/virtual", spec: {
  // @ts-expect-error The document has no dimension `site`.
  description: { dimension: "site" } } } } }));
wrong(defineWorkload({ ...header, dimensions: { site: { values: ["a"] } }, components: { service: { kind: "ltm/pool",
  // @ts-expect-error The document has no dimension `rack`.
  for_each: ["rack"] } } }));
wrong(defineWorkload({ ...header, components: { service: { kind: "ltm/pool", spec: { monitor: [
  // @ts-expect-error A path does not tell the kind of a monitor.
  "/Common/http"] } } } }));
wrong(defineWorkload({ ...header, components: { service: { kind: "ltm/pool", spec: { members: {
  // @ts-expect-error A member has a full path.
  "app:443": {} } } } } }));
wrong(defineWorkload({ ...header, components: { service: { kind: "ltm/pool", spec: { members: { "/P/app:443": {
  // @ts-expect-error A member has no field with this name.
  raito: 3 } } } } } }));
wrong(defineWorkload({ ...header, components: { tls: { kind: "ltm/profile/client-ssl", spec: {
  // @ts-expect-error A secret is a token, and never text.
  passphrase: "text" } } } }));
wrong(defineWorkload({ ...header, components: { routing: { kind: "ltm/policy", spec: { rules: {
  // @ts-expect-error Each rule needs its place.
  api: { actions: [] } } } } } }));
wrong(defineWorkload({ ...header, components: { routing: { kind: "ltm/policy", spec: { rules: { api: { ordinal: 1, actions: [
  // @ts-expect-error A condition or an action has no word `forwrd`.
  { forwrd: { select: true } }] } } } } } }));
wrong(defineWorkload({ ...header, components: {
  // @ts-expect-error A document can only borrow a VLAN.
  vlan: { kind: "net/vlan", name: "/Common/internal" } } }));
wrong(defineWorkload({ ...header, components: {
  // @ts-expect-error A borrowed object has no fields.
  service: { kind: "ltm/pool", management: "borrowed", spec: { "min-up-members": 1 } } } }));
wrong(defineWorkload({ ...header, components: { service: {
  // @ts-expect-error The catalogue has no kind with this name, and the document has no pack `ltm`.
  kind: "ltm/pol" } } }));
wrong(defineWorkload({ ...header, components: { service: { kind: "ltm/pool",
  // @ts-expect-error A component has no property with this name.
  rolle: "edge" } } }));
wrong(defineWorkload({ ...header, components: { answers: { kind: "gtm/pool/a", bridges: [
  // @ts-expect-error The other end of this bridge is a virtual server.
  { to: "answers", through: "gtm/server/virtual-servers", name: "/Common/edge" }] } } }));

// A program that makes a document from parts can name the type of one component, or leave the check to the core.
export const pool = (members: number): Component<"ltm/pool"> =>
  ({ kind: "ltm/pool", role: "edge", name: path, spec: { "min-up-members": members }, uses: { monitor: ["any"] } });
export const spec: ComponentSpec<"ltm/node"> = { address: "192.0.2.1" };
export const made: WorkloadDocument = { ...header, components: { [path]: pool(1), other: { kind, spec: { any: [1] } } } };
device.workloads.native(made, { placement: { edge: "a" }, requestId: "a" });
defineWorkload({ ...header, components: { a: { kind, spec: { any: 1 }, uses: { some: "b" } } } });

// The documents of the engines are typed too.
import * as as3 from "bigip-control/document/as3";
import * as declarativeApi from "bigip-control/document/declarativeApi";
import * as onboarding from "bigip-control/document/do";
const declared = { name: "web", partition: "Shop", resources: [] };
device.workloads.declared(declared, { owner: "payments", requestId: "a" });
device.workloads.declared(declarativeApi.parse(declared), { owner: "payments", requestId: "a" });
// @ts-expect-error A document of AS3 is not one of the Declarative API.
device.workloads.declared(as3.parse({ class: "ADC", schemaVersion: "3.54.0" }), { owner: "payments", requestId: "a" });
void device.baseline.onboardingPreview(onboarding.parse({ schemaVersion: "1.47.0", class: "Device" }));

// An AS3 declaration is text, its value or the result of parse, and a comparison gives open words.
const change = { tenant: "Shop", owner: "payments", requestId: "a" };
const adc = { class: "ADC", schemaVersion: "3.54.0" } as const;
const reviewed = device.workloads.as3(adc, change);
device.workloads.as3(as3.parse(adc), change);
// @ts-expect-error A deployment names its tenant.
device.workloads.as3(adc, { owner: "payments", requestId: "a" });
void device.workloads.renderFast({ name: "examples/simple_tcp", parameters: { port: 80 } }).then(application =>
  device.workloads.fast(application, { owner: "payments", requestId: "a" }));
// @ts-expect-error A FAST application comes from a render.
device.workloads.fast({ tenant: "Shop" }, { owner: "payments", requestId: "a" });
for (const { effect, key } of reviewed.tenantReviews.flatMap(review => review.changes)) {
  const word: string = effect === "delete" ? key.name : effect;
  void word;
}
