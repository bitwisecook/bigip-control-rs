// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Shows what AS3 changes for one tenant, and deploys the tenant. The program needs a BIG-IP with
// AS3, and the account of an administrator. Without --apply, it changes no object of the tenant.
// With --apply, it changes the device. Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD.

import BigipAdaptor
import BigipDriver
import BigipErrors
import BigipTransport
import Foundation

let arguments = CommandLine.arguments
let apply = arguments.count == 4 && arguments[3] == "--apply"
let environment = ProcessInfo.processInfo.environment
guard arguments.count == 3 || apply, let host = environment["BIGIP_HOST"],
    let account = environment["BIGIP_USERNAME"], let password = environment["BIGIP_PASSWORD"]
else {
    print("usage: As3Tenant DECLARATION TENANT [--apply], with BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD")
    exit(2)
}

// Read the declaration from the file. A secret must be a token, for example
// {"secret": "probe", "version": "1"}.
let declaration = try String(contentsOfFile: arguments[1], encoding: .utf8)

do {
    // Connect to the device with HTTPS. The library calls the function when it must log in.
    let https = try Connection.https(host, account: account)
    let providers = Providers.inMemory.credentials { _, _ in password }
    let device = try await Adaptor.open(["site": try RestDriver(https)], providers: providers).device("site")

    // Make a transaction for one tenant. AS3 owns the full partition of the tenant. The owner is the
    // name of your application. No other owner can change the partition after this.
    let change = try device.as3Workload(declaration, tenant: arguments[2], owner: "example-shop")

    // Compare the declaration with the device. AS3 changes no object of the tenant. AS3 keeps a
    // record of the comparison, so the account must have permission to change the device.
    try await change.compare()

    // Show each object that AS3 makes, changes or deletes. AS3 deletes an object that is in the
    // partition and not in the declaration.
    for review in try change.tenantReviews() {
        print("AS3 \(review.version)")
        for item in review.changes {
            // AS3 encrypts each secret again, so no comparison shows if a secret is another one.
            print(item.onlySecrets ? "can't compare the secret of" : item.effect.text, item.key)
        }
    }

    // Show the reasons that stop the change, and the steps without an undo. A device that the
    // laboratory did not test gives the code bigip.qualify.capability.
    let preview = try change.preview()
    for problem in preview.blockers { print("stopped: \(problem.code): \(problem.detail.message)") }
    for problem in preview.irreversible { print("no undo: \(problem.detail.message)") }

    // Deploy the tenant. The library compares the stored declaration again before the request. A
    // change of a different program after the preview gives an error, and the device stays the same.
    if apply { print("committed: \(try await change.commit().committed)") }
} catch let error as BigipError {
    print("failed: \(error.code): \(error.detail.message)")
    exit(1)
}
