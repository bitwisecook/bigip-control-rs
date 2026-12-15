// SPDX-License-Identifier: MIT

import { createClient, type Endpoint } from "../js/index.mjs";

const client = createClient(); // bigip-control-bridge on PATH
const source = process.argv[2] ?? "/Common/App/[2001:db8::1%0]:any";
const endpoint: Endpoint = client.endpoint(source);
console.log(endpoint.address, endpoint.routeDomain, endpoint.port);
console.log(endpoint.partition, endpoint.folder?.path, endpoint.portSpelling);
