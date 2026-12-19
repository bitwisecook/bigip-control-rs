// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip

// The trampolines: the context is a retained box, and the library releases it.

private final class ExchangeBox: Sendable {
    let exchange: any Exchange
    init(_ exchange: any Exchange) { self.exchange = exchange }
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
    let box = Unmanaged<ExchangeBox>.fromOpaque(context).takeUnretainedValue()
    let swiftRequest = Request(request)
    let exchange = box.exchange
    let result = callback { try await exchange.send(swiftRequest) }
    guard case .success(let response) = result else { return false }
    return response.write(to: answer)
}

/// A C exchange for a Swift exchange. Free it with bigip_exchange_free().
package func cExchange(_ exchange: any Exchange) throws(BigipError) -> OpaquePointer {
    let context = Unmanaged.passRetained(ExchangeBox(exchange) as AnyObject).toOpaque()
    var message: UnsafeMutablePointer<CChar>?
    guard let handle = bigip_exchange_new(sendTrampoline, context, release, &message) else {
        Unmanaged<AnyObject>.fromOpaque(context).release()
        throw failure("bigip.swift.exchange", message)
    }
    bigip_exchange_set_verifies_tls(handle, exchange.verifiesTLS)
    return handle
}

package func failure(_ code: String, _ message: UnsafeMutablePointer<CChar>?) -> BigipError {
    let text = message.map { String(cString: $0) } ?? "the library refused the function"
    bigip_parse_error_free(message)
    return .internal(ErrorDetail(code: code, errorClass: "internal", message: text))
}
