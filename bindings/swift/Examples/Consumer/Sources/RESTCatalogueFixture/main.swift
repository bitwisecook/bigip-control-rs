// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipDriver
import BigipTransport
import Foundation

// Send each read request of a list to a test server, and examine the reply. The test gives the
// list on the standard input.
let environment = ProcessInfo.processInfo.environment
guard let port = environment["BIGIP_REST_FIXTURE_PORT"], let ca = environment["BIGIP_REST_FIXTURE_CA"] else {
    fatalError("Run this client through the REST catalogue fixture")
}
let rest = try RestDriver(.https("localhost:\(port)", account: "reader", ca: .file(ca)))
let providers = Providers.inMemory.credentials { _, _ in "fixture" }

while let line = readLine() {
    let fields = line.split(separator: "\t", omittingEmptySubsequences: false).map(String.init)
    // Each line has an ID, a method, a route and its parameters. Only methods that read are
    // permitted.
    let method: RESTMethod
    switch fields[1] {
    case "GET": method = .get
    case "HEAD": method = .head
    case "OPTIONS": method = .options
    default: fatalError("Unexpected inspection method")
    }
    // The library puts the parameters in the route, and it encodes the query.
    let reply = try await rest.inspect(
        method, route: fields[2], parameters: Array(fields.dropFirst(3)),
        query: [
            URLQueryItem(name: "$select", value: "fullPath,generation"),
            URLQueryItem(name: "name", value: "a & b"),
            URLQueryItem(name: "probe", value: fields[0]),
        ],
        providers: providers)
    // The reply keeps its exact bytes, also when they are not text. It also keeps a header that is
    // there two times.
    let head = method == .head
    let body = head ? Data() : Data([0x20, 0, 0xff, 0x0a])
    let headers = reply.headers.filter { $0.name == "x-fixture" }.map(\.valueBytes)
    guard reply.status == (head ? 403 : 200), reply.body == body,
          headers == [Data("first".utf8), Data("second".utf8)] else {
        fatalError("Unexpected response for \(fields[1]) \(fields[2])")
    }
    print(fields[0])
}
