// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Read a Declarative Onboarding document as the native objects of BIG-IP, and follow their links.
//
// The program reads the document from the file in its argument. Without an argument, it uses a small document of its
// own. It does not connect to a device.
//
//     node onboarding.mts onboarding.json

import { readFileSync } from "node:fs";
import * as onboarding from "bigip-control/document/do";
import * as net from "bigip-control/model/net";

// Write the document as a literal. "satisfies" lets the compiler and the editor check each name and each word.
const edge = {
  class: "Device",
  schemaVersion: "1.47.0",
  Common: {
    class: "Tenant",
    internal: { class: "VLAN", tag: 10, mtu: 9000, interfaces: [{ name: "1.1", tagged: false }] },
    own: { class: "SelfIp", address: "192.0.2.5/24", vlan: "internal" },
    variables: { class: "DbVariables", "log.level": "debug" },
  },
} satisfies onboarding.DeviceJson;

// Read the document. The library finds the class of each block.
const file = process.argv[2];
const document = onboarding.parse(file === undefined ? edge : readFileSync(file, "utf8"));

// Look at the check first. An error is a value of a wrong type.
for (const { level, text } of document.findings) console.log(level, text);

// Find each block with a self IP address.
for (const block of document.all(onboarding.SelfIp)) {
  // The block becomes one object on BIG-IP. It has the class of its kind, and its full name.
  const self = block.object;
  console.log(block.node.path, "sets", self.kind, self.name, "to", self.address);

  // The object links to its VLAN. The document says "internal", and the link leads to the object of that block.
  const { vlan } = self;
  if (vlan instanceof net.Vlan) console.log("  it uses", vlan.name, "with the MTU", vlan.mtu);
}

// This class sets one object for each of its properties, so it has a list of them.
for (const block of document.all(onboarding.DbVariables)) {
  for (const variable of block.nativeObjects) console.log("variable", variable.name, "=", variable.value);
}

// A property that the document does not give is an error, and not a guess. Declarative Onboarding has a default for
// it, or keeps the value of the device.
const [first] = document.all(onboarding.Vlan);
try {
  console.log(first?.object.description);
} catch (error) {
  console.log(error instanceof Error ? error.message : error);
}
