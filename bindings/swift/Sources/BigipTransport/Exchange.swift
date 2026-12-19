// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/// An iControl REST exchange that you write: your HTTP client sends one request and gives the
/// answer. A sync or an async `send` satisfies it. `Connection.exchange(_:)` takes it.
///
/// The library calls `send` while a thread of a wait or of the library waits for it. The
/// function runs as a task on the global concurrent executor, never on an actor of the
/// program: hop to your actor in the function if you need one. A thrown error is no answer:
/// the library reports that the result is not known. Add the credentials and a time limit, and
/// do not follow a redirect.
public protocol Exchange: Sendable {
    /// True if `send` verifies the certificate of the appliance. The library sends a secret
    /// only through an exchange that does.
    var verifiesTLS: Bool { get }
    /// Sends one request one time, and gives the answer of the device, with any status.
    func send(_ request: Request) async throws -> Response
}

extension Exchange {
    public var verifiesTLS: Bool { false }
}

/// An exchange from a function.
public struct ExchangeFunction: Exchange {
    public let verifiesTLS: Bool
    private let function: @Sendable (Request) async throws -> Response

    public init(verifiesTLS: Bool = false, _ send: @escaping @Sendable (Request) async throws -> Response) {
        self.verifiesTLS = verifiesTLS
        function = send
    }

    public func send(_ request: Request) async throws -> Response {
        try await function(request)
    }
}
