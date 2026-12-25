// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Shows the pools of a device from a cache, and then from the device. The program connects to a
// device over HTTPS and SSH. It only reads, and it changes nothing. Set BIGIP_HOST, BIGIP_USERNAME,
// BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS first. With BIGIP_TMSH_TRANSPORT=rest, it sends the tmsh
// commands over iControl REST and does not use SSH.

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipModel
import BigipSecret
import BigipTransport
import Foundation

func setting(_ name: String, _ fallback: String? = nil) -> String {
    if let value = ProcessInfo.processInfo.environment[name], !value.isEmpty { return value }
    if let fallback { return fallback }
    print("Set \(name)")
    exit(2)
}

func https() throws -> Connection {
    let authority = "\(setting("BIGIP_HOST")):\(setting("BIGIP_REST_PORT", "443"))"
    // Give the certificate authority of your company or your lab in BIGIP_CA_FILE if it is not a public one.
    let ca = setting("BIGIP_CA_FILE", "")
    if !ca.isEmpty { return try .https(authority, account: setting("BIGIP_USERNAME"), ca: .file(ca)) }
    // The tests use a local server without a certificate that a client can verify. Only for that server,
    // and only if the test asks for it, the connection does not verify the certificate.
    let fixture = setting("BIGIP_HOST") == "127.0.0.1" && setting("BIGIP_REST_TEST_INSECURE", "0") == "1"
    return try .https(authority, account: setting("BIGIP_USERNAME"), verifyTLS: !fixture)
}

func shell(_ https: Connection) throws -> Connection {
    if setting("BIGIP_TMSH_TRANSPORT", "ssh") == "rest" { return try .shellOverRest(https) }
    return try .ssh(
        "\(setting("BIGIP_HOST")):\(setting("BIGIP_SSH_PORT", "22"))", account: setting("BIGIP_USERNAME"),
        knownHosts: setting("BIGIP_KNOWN_HOSTS"))
}

do {
    // Make one driver for each connection. This step does not connect to the device.
    let connection = try https()
    let rest = try RestDriver(connection)
    let tmsh = try TmshDriver(shell(connection))

    // Put the two drivers in a list. A read uses iControl REST first.
    // The tmsh driver gives what iControl REST does not have.
    let both = try DriverList([rest, tmsh])

    // Put a cache in front of the list. It keeps each answer for a maximum of five minutes.
    // The result is a driver, so you can also put it in another list.
    let driver = try CachedDriver(both, maxAge: .seconds(5 * 60))

    // Open the device. The adaptor does not know that the driver has a cache.
    // The library asks for the password at each login, and does not keep it.
    let providers = Providers.inMemory.credentials { _, _ in setting("BIGIP_PASSWORD") }
    let device = try await Adaptor.open(["site": driver], providers: providers).device("site")

    // Load the pools two times. The first load reads from the device.
    // The second load uses the cache and sends no request.
    _ = try await device.load(Ltm.Pool.self)
    let view = try await device.load(Ltm.Pool.self)

    // Show each pool. The types and the links are the same as without a cache.
    for pool in try view.all(Ltm.Pool.self) {
        print("\(pool.name): \(try pool.members.count) members")
    }

    // Show the age of the data. The view keeps the time at which the device answered.
    if let time = view.readAt {
        print("the data is \(Int(Date().timeIntervalSince(time))) seconds old")
    }

    // Load the pools from the device again. Use this step when the age of the data is important.
    // The cache keeps the new answer. A write always reads from the device, so it does not need this step.
    let fresh = try await device.load(Ltm.Pool.self, maxAge: .zero)
    print("the device has \(try fresh.all(Ltm.Pool.self).count) pools now")

    // Show what the cache holds, and how many answers it gave.
    for cache in try device.caches() {
        print("\(cache.entries) answers kept, \(cache.hits) given")
    }
} catch let error as BigipError {
    // The code of an error does not change between versions, thus a script can use it.
    print("\(error.code): \(error)")
    exit(1)
}
