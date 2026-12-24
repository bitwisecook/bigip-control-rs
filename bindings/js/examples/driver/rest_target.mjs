// SPDX-License-Identifier: MIT

// Show the encoded path and query of an iControl REST request for one pool member.
//
// The program only makes the text. It does not connect to a device.
//
//     node rest_target.mjs /Common/app/pool

import { Route } from "bigip-control";

// Select a route template. It has one part in braces for each name.
const pool = process.argv[2] ?? "/Common/app/pool";
const template = "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}";

// Fill the template. In a URL, BIG-IP uses "~" in place of "/", and "%25" for the route domain sign "%".
// The library does this, and it also encodes the query. A name that does not fit the template gives an error.
const query = { name: "a & b", $select: "fullPath,generation" };
console.log(Route.requestTarget(template, [pool, "/Common/2001:db8::1%7.443"], query));
