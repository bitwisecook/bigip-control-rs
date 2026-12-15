// SPDX-License-Identifier: MIT

import { createClient, type Query } from "../js/index.mjs";

declare const process: { argv: string[] };

const client = createClient();
const pool = process.argv[2] ?? "/Common/app/pool";
const template = "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}";
const query: Query = { name: "a & b", $select: "fullPath,generation" };
const target: string = client.restRequestTarget(template, [pool, "/Common/2001:db8::1%7.443"], query);
console.log(target);
