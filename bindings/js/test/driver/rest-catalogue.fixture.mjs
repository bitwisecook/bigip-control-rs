// SPDX-License-Identifier: MIT

import { readFileSync } from "node:fs";
import { createClient } from "../../index.mjs";

const client = createClient();
for (const line of readFileSync(0, "utf8").trimEnd().split("\n")) {
  const [template, ...parameters] = line.split("\t");
  console.log(client.restRequestTarget(template, parameters));
}
