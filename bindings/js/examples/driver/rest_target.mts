// SPDX-License-Identifier: MIT

import { Route, type Query } from "../../index.mjs";

declare const process: { argv: string[] };

const pool = process.argv[2] ?? "/Common/app/pool";
const template = "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}";
const query: Query = { name: "a & b", $select: "fullPath,generation" };
console.log(Route.requestTarget(template, [pool, "/Common/2001:db8::1%7.443"], query));
