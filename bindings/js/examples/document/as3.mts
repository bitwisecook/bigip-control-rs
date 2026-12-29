// SPDX-License-Identifier: MIT

// Read an AS3 declaration, follow its links, and check a change to it.
//
// The program reads the declaration from the file in its argument. Without an argument, it uses a small declaration
// of its own. It does not connect to a device.
//
//     node as3.mts declaration.json

import { readFileSync } from "node:fs";
import { DeviceLink } from "bigip-control/document";
import * as as3 from "bigip-control/document/as3";

// Write a declaration as a literal. "satisfies" lets the compiler and the editor check each name and each word.
const shop = {
  class: "ADC",
  schemaVersion: "3.54.0",
  shop: {
    class: "Tenant",
    web: {
      class: "Application",
      service: {
        class: "Service_HTTPS",
        virtualAddresses: ["192.0.2.10"],
        pool: "web_pool",
        serverTLS: { bigip: "/Common/clientssl" },
      },
      web_pool: {
        class: "Pool",
        monitors: ["http", { use: "health" }],
        members: [{ servicePort: 8080, serverAddresses: ["198.51.100.1", "198.51.100.2"] }],
      },
      health: { class: "Monitor", monitorType: "http", send: "GET /health HTTP/1.0\r\n\r\n", receive: "ok" },
    },
  },
} satisfies as3.AdcJson;

// Read the declaration. The library finds the class of each block and the target of each link.
const file = process.argv[2];
const declaration = as3.parse(file === undefined ? shop : readFileSync(file, "utf8"));

// Look at the check first. An error is a value of a wrong type. A warning can be correct for a newer version of AS3.
for (const { level, text } of declaration.findings) console.log(level, text);

// Find each HTTPS service, in all tenants and applications.
for (const service of declaration.all(as3.ServiceHttps)) {
  // The port is not in the declaration, so this read gives the default of AS3.
  console.log(service.node.path, "port", service.virtualPort, service.node.has("virtualPort") ? "" : "(default)");

  // A link to an object of the same declaration gives that object. A link to an object of the device gives its path.
  const { pool } = service;
  if (pool instanceof DeviceLink) console.log("  the pool is on the device:", pool.path);
  if (!(pool instanceof as3.Pool)) continue;

  // Continue through the pool to its members.
  for (const member of pool.members ?? []) console.log("  member", member.serverAddresses, member.servicePort);

  // A monitor is a word of AS3, such as "http", or an object. Its type selects its class, and thus its properties.
  for (const monitor of pool.monitors ?? []) {
    if (monitor instanceof as3.MonitorHttp) console.log("  monitor", monitor.node.name, "expects", monitor.receive);
  }

  // Go back: find each object that uses the pool.
  for (const { object } of pool.node.usedBy) console.log("  used by", object.node.path);
}

// A document cannot change. To change it, copy its JSON, edit the copy, and read it again.
const copy = structuredClone(shop);
copy.shop.web.service.pool = "web_pol";

// The new read checks the change. This name leads to no object, so the read of the link is an error.
const [changed] = as3.parse(copy).all(as3.ServiceHttps);
try {
  console.log(changed?.pool);
} catch (error) {
  console.log(error instanceof Error ? error.message : error);
}
