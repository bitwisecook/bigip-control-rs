// SPDX-License-Identifier: MIT

// Show the certificate and the key of each client SSL profile of a virtual server.
//
// The program reads a UCS archive. It does not connect to a device, and it changes nothing.
//
//     node certificate_path.mts backup.ucs /Shop/checkout

import { Adaptor, ArchiveDriver, Connection, isBigipError } from "bigip-control";
import * as ltm from "bigip-control/model/ltm";

const [archive, name] = process.argv.slice(2);
if (archive === undefined || name === undefined) {
  throw new Error("usage: certificate_path ARCHIVE VIRTUAL_SERVER");
}

// Open the archive as a device. A live device uses the same steps after this one.
const driver = new ArchiveDriver(Connection.file(archive), { format: "ucs" });
const adaptor = await Adaptor.open({ backup: driver });
const device = adaptor.device("backup");

// Load the virtual servers and all the objects on the two paths.
// This is the only step that reads. The steps after it use the view.
const view = await device.load({
  kind: "ltm/virtual",
  follow: ["profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"],
});
const server = ltm.Virtual.find(view, name);
if (server === undefined) throw new Error(`the archive has no virtual server ${name}`);

// A virtual server can have many profiles, for example TCP and HTTP.
// Use only the client SSL profiles, because they hold the certificates for clients.
for (const profile of server.profiles.of(ltm.ProfileClientSsl)) {
  // A profile can have more than one pair, for example one for RSA and one for ECDSA.
  for (const entry of profile.certKeyChain.values()) {
    // Follow the links to the certificate and to the key.
    const { cert: certificate, key } = entry;
    if (certificate === null || key === null) continue;

    // Show the serial number. The library reads it from the certificate file.
    console.log("certificate", certificate.name, certificate.serialNumber);

    // Compare the public key of the certificate with the public key of the key.
    // A key with a passphrase gives an error, because the archive does not show its public key.
    try {
      console.log(certificate.matches(key) ? "the pair matches" : "the pair does not match");
    } catch (error) {
      if (!isBigipError(error)) throw error;
      console.log("no answer:", error.code);
    }
  }
}

// Close the adaptor, so that the library releases the archive.
await adaptor.close();
