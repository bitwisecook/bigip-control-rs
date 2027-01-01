// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipTransport

// Show the facts about the certificates and the SSL profiles of a saved configuration. The program
// reads two files. It connects to no device.
func load(_ path: String, format: ArchiveFormat) async throws -> View {
    let driver = try ArchiveDriver(.file(path), format: format)
    let adaptor = try await Adaptor.open(["archive": driver])
    return try await adaptor.device("archive").load(kinds: [
        "sys/file/ssl-cert", "ltm/profile/client-ssl", "ltm/profile/server-ssl", "ltm/cipher/group", "ltm/cipher/rule",
    ])
}

let args = CommandLine.arguments
precondition(args.count == 3)
// A UCS archive has the certificate files, so the library can read each certificate in them.
let bundle = try await load(args[1], format: .ucs).certificateFindings()
precondition(bundle.certificates.count == 4 && bundle.unread.isEmpty)
// One file can have a chain. The position tells the place of a certificate in the file.
let leaf = bundle.certificates[1]
let issuer = bundle.certificates[2]
precondition(leaf.path == "/Common/www.crt" && leaf.position == 1)
precondition(leaf.subject == "CN=www.example.test,O=Example,C=AU" && leaf.issuer.contains("Example Issuing CA"))
precondition(leaf.expires.seconds == 1_804_895_999 && leaf.expires.nanoseconds == 0)
precondition(leaf.key.algorithm == "ec" && leaf.key.bits == 256 && leaf.key.curve == "prime256v1")
precondition(issuer.path == leaf.path && issuer.position == 2 && issuer.key.curve == nil)

// An SCF file does not have the certificates. The library reports them as unread, with a reason.
let saved = try await load(args[2], format: .scf)
let unread = try saved.certificateFindings()
precondition(unread.certificates.isEmpty && unread.unread.count == 3)
precondition(unread.unread[1].path == "/Common/www.crt" && !unread.unread[1].reason.isEmpty)
// The profiles are in the SCF file. Each of them has a list of ciphers, or the name of a cipher
// group.
let profiles = try saved.sslProfileFindings()
precondition(profiles.count == 5 && profiles[0].side == .clientside)
precondition(profiles[0].ciphers == .suites("ECDHE:!RC4"))
precondition(profiles[1].ciphers == .group("/Common/pqc") && profiles[1].postQuantumGroups == ["X25519MLKEM768"])
precondition(profiles[2].ciphers == .group("/Common/pqc") && profiles[2].postQuantumGroups == [])
precondition(profiles[3].ciphers == nil && profiles[3].postQuantumGroups == nil)
precondition(profiles[4].side == .serverside && profiles[4].ciphers == .group("/Common/f5-default"))
print("Swift TLS findings verified")
