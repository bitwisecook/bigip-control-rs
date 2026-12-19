// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipTransport

/// How the adaptor reaches the device of an authority.
public struct Profile: Sendable {
    indirect enum Source: Sendable {
        case fixture(FixtureDevice)
        case tmsh(FixtureDevice)
        case rest(any RestDriver)
        case archive(name: String, content: [UInt8])
        case ordered([Profile])
    }

    let source: Source

    /// iControl REST of the fixture device, for tests.
    public static func fixture(_ device: FixtureDevice) -> Profile {
        Profile(source: .fixture(device))
    }

    /// tmsh of the fixture device, for tests.
    public static func tmsh(_ device: FixtureDevice) -> Profile {
        Profile(source: .tmsh(device))
    }

    /// One device through more than one driver, in this order, such as
    /// `.ordered([.rest(driver), .tmsh(fixture)])`. A read uses the next driver only when the one
    /// before it did not send. A write goes through the first driver that carries the whole
    /// change; when none does, it runs as ordered groups, which need
    /// `Transaction.acceptOrdered()`. Each part is a REST or a tmsh profile: `Adaptor.open`
    /// refuses another part with `bigip.profile.drivers`.
    public static func ordered(_ parts: [Profile]) -> Profile {
        Profile(source: .ordered(parts))
    }

    /// iControl REST through your driver.
    public static func rest(_ driver: some RestDriver) -> Profile {
        Profile(source: .rest(driver))
    }

    /// iControl REST through a function.
    public static func rest(
        verifiesTLS: Bool = false, _ send: @escaping @Sendable (Request) async throws -> Response
    ) -> Profile {
        Profile(source: .rest(RestDriverFunction(verifiesTLS: verifiesTLS, send)))
    }

    /// An archive (UCS or SCF) from bytes. It is read-only.
    public static func archive(name: String, content: [UInt8]) -> Profile {
        Profile(source: .archive(name: name, content: content))
    }
}
