// SPDX-License-Identifier: MIT

import { readFileSync } from "node:fs";
import { Route } from "../../index.mjs";

for (const line of readFileSync(0, "utf8").trimEnd().split("\n")) {
  const [template, ...parameters] = line.split("\t");
  console.log(Route.requestTarget(template, parameters));
}
