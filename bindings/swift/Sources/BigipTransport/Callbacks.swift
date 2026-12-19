// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip

// The trampolines: the context is a retained box, and the library releases it.

private final class DriverBox: Sendable {
    let driver: any RestDriver
    init(_ driver: any RestDriver) { self.driver = driver }
}

package func release(_ context: UnsafeMutableRawPointer?) {
    guard let context else { return }
    Unmanaged<AnyObject>.fromOpaque(context).release()
}

private func sendTrampoline(
    _ context: UnsafeMutableRawPointer?, _ request: UnsafePointer<bigip_rest_message>?,
    _ answer: OpaquePointer?
) -> Bool {
    guard let context, let request, let answer else { return false }
    let box = Unmanaged<DriverBox>.fromOpaque(context).takeUnretainedValue()
    let swiftRequest = Request(request)
    let driver = box.driver
    let result = callback { try await driver.send(swiftRequest) }
    guard case .success(let response) = result else { return false }
    return response.write(to: answer)
}

/// A C driver for a Swift driver. Free it with bigip_rest_driver_free().
package func cDriver(_ driver: any RestDriver) throws(BigipError) -> OpaquePointer {
    let context = Unmanaged.passRetained(DriverBox(driver) as AnyObject).toOpaque()
    var message: UnsafeMutablePointer<CChar>?
    guard let handle = bigip_rest_driver_new(sendTrampoline, context, release, &message) else {
        Unmanaged<AnyObject>.fromOpaque(context).release()
        throw failure("bigip.swift.driver", message)
    }
    bigip_rest_driver_set_verifies_tls(handle, driver.verifiesTLS)
    return handle
}

package func failure(_ code: String, _ message: UnsafeMutablePointer<CChar>?) -> BigipError {
    let text = message.map { String(cString: $0) } ?? "the library refused the function"
    bigip_parse_error_free(message)
    return .internal(ErrorDetail(code: code, errorClass: "internal", message: text))
}
