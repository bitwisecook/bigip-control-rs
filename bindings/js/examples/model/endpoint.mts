// SPDX-License-Identifier: MIT

import { Endpoint } from "../../index.mjs";

const source = process.argv[2] ?? "/Common/App/[2001:db8::1%0]:any";
const endpoint: Endpoint = Endpoint.parse(source);
console.log(endpoint.address, endpoint.routeDomain, endpoint.port);
console.log(endpoint.partition, endpoint.folder?.path, endpoint.portSpelling);
