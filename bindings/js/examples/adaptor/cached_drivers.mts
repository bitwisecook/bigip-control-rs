// SPDX-License-Identifier: MIT

// Show the pools of a device from a cache, and then from the device.
//
// The program connects to a device over HTTPS and SSH. It only reads, and it changes nothing. It needs BIGIP_HOST,
// BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS in the environment. With BIGIP_TMSH_TRANSPORT=rest, it sends the
// tmsh commands over iControl REST and does not use SSH.
//
//     node cached_drivers.mts

import { Adaptor, CachedDriver, Connection, DriverList, RestDriver, TmshDriver } from "bigip-control";
import { Pool } from "bigip-control/model/ltm";

const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password, BIGIP_KNOWN_HOSTS: knownHosts = "",
  BIGIP_REST_PORT: port = "443", BIGIP_REST_TEST_INSECURE: insecure, BIGIP_TMSH_TRANSPORT: transport } = process.env;
if (!host || !account || password === undefined) {
  throw new Error("Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD");
}

// Connect to the management address with HTTPS, and verify the TLS certificate of the device.
// The verification stops only for the test device of this repository, which has no certificate.
const https = Connection.https(`${host}:${port}`, account, {
  verifyTls: !(host === "127.0.0.1" && insecure === "1"),
  caFile: process.env.BIGIP_CA_FILE,
});
const shell = transport === "rest" ? Connection.shellOverRest(https) : Connection.ssh(host, account, knownHosts);

// Put the two drivers in a list. A read uses iControl REST first.
// The tmsh driver gives what iControl REST does not have.
const both = new DriverList([new RestDriver(https), new TmshDriver(shell)]);

// Put a cache in front of the list. It keeps each answer for a maximum of five minutes.
// The result is a driver, so you can also put it in another list.
const driver = new CachedDriver(both, { maxAge: 5 * 60_000 });

// Open the device. The adaptor does not know that the driver has a cache.
const adaptor = await Adaptor.open({ site: driver }, { credentials: () => password });
const device = adaptor.device("site");

// Load the pools two times. The first load reads from the device.
// The second load uses the cache and sends no request.
await device.load({ kind: "ltm/pool" });
const view = await device.load({ kind: "ltm/pool" });

// Show each pool. The types and the links are the same as without a cache.
for (const [name, pool] of Pool.allIn(view)) console.log(`${name}: ${pool.members.size} members`);

// Show the age of the data. The view keeps the time at which the device answered.
if (view.readAt !== null) {
  const seconds = Math.floor((Date.now() - view.readAt.getTime()) / 1000);
  console.log(`the data is ${seconds} seconds old`);
}

// Load the pools from the device again. Use this step when the age of the data is important.
// The cache keeps the new answer. A write always reads from the device, so it does not need this step.
const fresh = await device.load({ kind: "ltm/pool", maxAge: 0 });
console.log(`the device has ${Pool.allIn(fresh).size} pools now`);

// Show what the cache holds, and how many answers it gave.
for (const cache of device.caches()) console.log(`${cache.entries} answers kept, ${cache.hits} given`);

// Close the adaptor. The library then ends its session on the device.
await adaptor.close();
