// SPDX-License-Identifier: MIT

import { createClient } from "../js/index.mjs";

const client = createClient();
const pool = process.argv[2] ?? "/Common/app/pool";
const template = "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}";
console.log(client.restRequestTarget(template, [pool, "/Common/2001:db8::1%7.443"], {
  name: "a & b",
  $select: "fullPath,generation",
}));
