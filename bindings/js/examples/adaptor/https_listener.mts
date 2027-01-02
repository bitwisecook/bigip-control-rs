// SPDX-License-Identifier: MIT

// Create an HTTPS virtual server, change it and remove it.
//
// The program uses a simulated device, so it needs no address and no password. It changes only the objects that it
// creates.
//
//     node https_listener.mts

import { Adaptor, Connection, type Device, FixtureDevice, RestDriver } from "bigip-control";
import { Pool, ProfileClientSsl, Virtual } from "bigip-control/model/ltm";

const server = "/Common/192.0.2.21:8080";

/** The keys of the three objects. */
function keysOf(device: Device) {
  return {
    pool: Pool.keyOf(device, "/Common/shop"),
    tls: ProfileClientSsl.keyOf(device, "/Common/shop-tls"),
    listener: Virtual.keyOf(device, "/Common/shop-https"),
  };
}

async function create(device: Device): Promise<void> {
  const { pool, tls, listener } = keysOf(device);
  // Put all the objects in one transaction. The device creates all of them, or none.
  await using tx = device.transaction({ requestId: "shop-create" });

  // The pool sends the traffic to one web server.
  tx.add(pool, { "load-balancing-mode": "round-robin" });
  tx.add(pool.part("ltm/pool/members", server), { address: "192.0.2.21", ratio: 1 });

  // The client SSL profile has the site name that a browser asks for.
  // It uses the certificate and key of its parent profile, which each device has.
  tx.add(tls, { "server-name": "shop.example.test" });

  // The virtual server receives the HTTPS traffic and sends it to the pool.
  tx.add(listener, { destination: "/Common/192.0.2.10:443", "ip-protocol": "tcp", "default-pool": pool.name });
  // The profile is for the connections from the clients.
  tx.add(listener.part("ltm/virtual/profiles", tls.name), { context: "clientside" });

  // Read the device, then make sure that nothing blocks the change. The preview writes nothing.
  await tx.load();
  const preview = tx.preview();
  if (!preview.ready) throw new Error(preview.blockers.map(blocker => blocker.message).join("\n"));
  // Write the change.
  if (!(await tx.commit()).committed) throw new Error("the device did not create the objects");
}

async function show(device: Device): Promise<void> {
  const { tls, listener } = keysOf(device);
  // Read the virtual server again, and follow its link to the pool.
  const virtual = (await device.load({ keys: [listener], follow: ["default-pool"] })).get(Virtual, listener);
  // Read the client SSL profile.
  const profile = (await device.load({ keys: [tls] })).get(ProfileClientSsl, tls);
  // Each line has the address, the site name, and the web server with its ratio.
  for (const [name, member] of virtual?.defaultPool?.members ?? []) {
    console.log(`${virtual?.destination} ${profile?.serverName} -> ${name} ratio ${member.ratio}`);
  }
}

async function change(device: Device): Promise<void> {
  const { pool, tls } = keysOf(device);
  // Change the site name of the profile and the ratio of the member, in one transaction.
  await using tx = device.transaction({ requestId: "shop-change" });
  tx.set(tls, ["server-name"], "store.example.test");
  tx.set(pool, ["members", server, "ratio"], 3);
  if (!(await tx.commit()).committed) throw new Error("the device did not change the objects");
}

async function remove(device: Device): Promise<void> {
  const { pool, tls, listener } = keysOf(device);
  // Delete the virtual server first, because it uses the profile and the pool.
  await using tx = device.transaction({ requestId: "shop-remove" });
  for (const key of [listener, tls, pool]) tx.delete(key);
  if (!(await tx.commit()).committed) throw new Error("the device did not remove the objects");
}

// The simulated device has one pool, which belongs to another application.
const simulator = FixtureDevice.withPool("/Common/other", [["/Common/web9:80", 1]]);
await using adaptor = await Adaptor.open({ edge: new RestDriver(Connection.fixture(simulator)) });
const device = adaptor.device("edge");
await create(device);
await show(device);
await change(device);
await show(device);
await remove(device);
// Read the names again. Only the pool of the other application stays.
const left = [...await device.names("ltm/virtual"), ...await device.names("ltm/pool")];
console.log("After the removal:", ...left.map(key => key.name));
