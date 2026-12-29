// SPDX-License-Identifier: MIT

// Show the parts of a destination: the address, the route domain, the port and the folder.
//
// The program reads the destination from its argument. It does not connect to a device.
//
//     node endpoint.mts "/Common/192.0.2.10%3:443"

import { Endpoint } from "bigip-control";

// A virtual server has its destination as one text. Parse that text.
// This class knows each form that BIG-IP uses, also IPv6 and the names of services.
const source = process.argv[2] ?? "/Common/App/[2001:db8::1%0]:any";
const endpoint = Endpoint.parse(source);

// The port "any" is the number 0. A part that the text does not have is null.
console.log(endpoint.address, endpoint.routeDomain, endpoint.port);

// The spelling of the port stays available, because BIG-IP can show "any" or "0".
console.log(endpoint.partition, endpoint.folder?.path, endpoint.portSpelling);
