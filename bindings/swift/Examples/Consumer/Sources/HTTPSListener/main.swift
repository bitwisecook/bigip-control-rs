// SPDX-License-Identifier: MIT

// Creates an HTTPS virtual server, changes it and removes it. The program uses a simulated device, so
// it needs no address and no password. It changes only the objects that it creates.

import BigipAdaptor
import BigipDriver
import BigipModel
import BigipTransport

let server = "/Common/192.0.2.21:8080"
let pool = Key(kind: "ltm/pool", name: "/Common/shop")
let tls = Key(kind: "ltm/profile/client-ssl", name: "/Common/shop-tls")
let listener = Key(kind: "ltm/virtual", name: "/Common/shop-https")

func create(_ device: Device) async throws {
    // Put all the objects in one transaction. The device creates all of them, or none.
    let tx = try device.transaction(requestID: "shop-create")

    // The pool sends the traffic to one web server.
    try tx.add(pool, ["load-balancing-mode": .text("round-robin")])
    try tx.add(
        pool.part(kind: "ltm/pool/members", name: server),
        ["address": .text("192.0.2.21"), "ratio": .integer(1)])

    // The client SSL profile has the site name that a browser asks for.
    // It uses the certificate and key of its parent profile, which each device has.
    try tx.add(tls, ["server-name": .text("shop.example.test")])

    // The virtual server receives the HTTPS traffic and sends it to the pool.
    try tx.add(
        listener,
        [
            "destination": .text("/Common/192.0.2.10:443"), "ip-protocol": .text("tcp"),
            "default-pool": .text(pool.name),
        ])
    // The profile is for the connections from the clients.
    try tx.add(
        listener.part(kind: "ltm/virtual/profiles", name: tls.name), ["context": .text("clientside")])

    // Read the device, then make sure that nothing blocks the change. The preview writes nothing.
    try await tx.load()
    let preview = try tx.preview()
    guard preview.isReady else { fatalError("Not ready: \(preview.blockers)") }
    // Write the change.
    guard try await tx.commit().committed else { fatalError("The device did not create the objects") }
}

func show(_ device: Device) async throws {
    // Read the virtual servers again, and follow their links to the pools.
    let view = try await device.load(Ltm.Virtual.self, follow: ["default-pool"])
    let virtual = try view.object(Ltm.Virtual.self, named: listener.name)
    // Read the client SSL profile.
    let profiles = try await device.load(Ltm.ProfileClientSsl.named(tls.name))
    let profile = try profiles.object(Ltm.ProfileClientSsl.self, named: tls.name)
    guard let destination = try virtual.destination, let site = try profile.serverName,
        let backend = try virtual.defaultPool
    else { fatalError("The virtual server is not complete") }
    // Each line has the address, the site name, and the web server with its ratio.
    for member in try backend.members {
        print("\(destination) \(site) -> \(member.name) ratio \(try member.ratio ?? 0)")
    }
}

func change(_ device: Device) async throws {
    // Change the site name of the profile and the ratio of the member, in one transaction.
    let tx = try device.transaction(requestID: "shop-change")
    try tx.edit(Ltm.ProfileClientSsl.named(tls.name)) { $0.serverName = "store.example.test" }
    try tx.edit(Ltm.Pool.named(pool.name)) { $0.members[server].ratio = 3 }
    guard try await tx.commit().committed else { fatalError("The device did not change the objects") }
}

func remove(_ device: Device) async throws {
    // Delete the virtual server first, because it uses the profile and the pool.
    let tx = try device.transaction(requestID: "shop-remove")
    for key in [listener, tls, pool] { try tx.delete(key) }
    guard try await tx.commit().committed else { fatalError("The device did not remove the objects") }
}

// The simulated device has one pool, which belongs to another application.
let simulator = try FixtureDevice.pool("/Common/other", members: [("/Common/web9:80", 1)])
let adaptor = try await Adaptor.open(["edge": try RestDriver(.fixture(simulator))])
let device = try adaptor.device("edge")
try await create(device)
try await show(device)
try await change(device)
try await show(device)
try await remove(device)
// Read the names again. Only the pool of the other application stays.
var left: [String] = []
for kind in ["ltm/virtual", "ltm/pool"] { left += try await device.names(kind: kind).map(\.name) }
print("After the removal:", left.joined(separator: " "))
