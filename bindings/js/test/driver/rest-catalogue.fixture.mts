// SPDX-License-Identifier: MIT

import { createClient } from "../../index.mjs";

declare const process: {
  stdin: AsyncIterable<string> & { setEncoding(encoding: "utf8"): void };
};

const client = createClient();
process.stdin.setEncoding("utf8");
let input = "";
for await (const chunk of process.stdin) input += chunk;
for (const line of input.trimEnd().split("\n")) {
  const [template, ...parameters] = line.split("\t");
  const target: string = client.restRequestTarget(template, parameters);
  console.log(target);
}
