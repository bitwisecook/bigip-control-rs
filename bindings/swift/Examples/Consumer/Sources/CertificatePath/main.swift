// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Shows the certificate and the key of each client SSL profile of a virtual server. The program
// reads a UCS archive. It does not connect to a device, and it changes nothing.

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipModel
import BigipTransport
import Foundation

let arguments = CommandLine.arguments
guard arguments.count == 3 else {
    print("usage: CertificatePath ARCHIVE VIRTUAL_SERVER")
    exit(2)
}

// Open the archive as a device. A live device uses the same steps after this one.
let driver = try ArchiveDriver(.file(arguments[1]), format: .ucs)
let device = try await Adaptor.open(["backup": driver]).device("backup")

// Load the virtual servers and all the objects on the two paths.
// This is the only step that reads. The steps after it use the view.
let view = try await device.load(
    Ltm.Virtual.self, follow: ["profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"])

do {
    let server = try view.object(Ltm.Virtual.self, named: arguments[2])

    // A virtual server can have many profiles, for example TCP and HTTP.
    // Use only the client SSL profiles, because they hold the certificates for clients.
    for profile in try server.profiles.objects(Ltm.ProfileClientSsl.self) {
        // A profile can have more than one pair, for example one for RSA and one for ECDSA.
        for entry in try profile.certKeyChain {
            // Follow the links to the certificate and to the key.
            // A nil shows that the profile does not have one.
            guard let certificate = try entry.cert, let key = try entry.key else { continue }

            // Show the serial number. The library reads it from the certificate file.
            print("certificate \(certificate.name) \(try certificate.serialNumber ?? "-")")

            // Compare the public key of the certificate with the public key of the key.
            // A key with a passphrase gives an error, because the archive does not show its public key.
            do {
                print(try certificate.matches(key) ? "the pair matches" : "the pair does not match")
            } catch {
                print("no answer: \(error.code)")
            }
        }
    }
} catch BigipError.notFound(let detail) {
    // The archive does not have a virtual server with this name.
    print(detail.message)
    exit(1)
}
