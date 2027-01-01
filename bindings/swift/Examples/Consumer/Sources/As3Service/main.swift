// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Shows the pool and the certificates of each HTTPS service in an AS3 declaration.
//
// The program reads a file. It does not connect to a device, and it changes nothing.
//
//   swift run As3Service declaration.json

import BigipDocument
import Foundation

guard CommandLine.arguments.count == 2 else {
    FileHandle.standardError.write(Data("usage: As3Service declaration.json\n".utf8))
    exit(2)
}

// Read the declaration. The library finds each block, each default and each link.
let declaration = try As3.parse(String(contentsOfFile: CommandLine.arguments[1], encoding: .utf8))

// Show what does not follow the types of AS3. The program continues, because a warning can be
// correct for another version of AS3.
for finding in declaration.findings { print(finding) }

// Take each HTTPS service, in each application of each tenant.
for service in declaration.all(As3.ServiceHttps.self) {
    // The declaration does not have to give the port. Its default is then 443. The port can also be
    // a list of ports, so the value tells which one it is.
    if case .integer(let port) = try service.virtualPort { print("\(service.node), port \(port)") }

    // Follow the link to the pool. It can lead to a pool in the declaration, or to a pool that is
    // already on the device. For the second, the block is nil.
    if let pool = try service.pool?.block {
        print("  pool \(pool.node), \(try pool.loadBalancingMode.text)")
    }

    // The service can use a client SSL profile that is already on the device. The declaration then
    // has no certificate to show.
    guard let tls = try service.serverTLS?.block as? As3.TlsServer else { continue }

    // Each entry has a link to a certificate. The certificate has its key beside it. Do not print
    // the key. Only tell if the declaration gives one.
    for entry in try tls.certificates {
        guard let certificate = try entry.certificate.block else { continue }
        let key = try certificate.privateKey == nil ? "without" : "with"
        print("  certificate \(certificate.node), \(key) its key")
    }
}
