// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_TRANSPORT_HPP
#define TCL_LSP_BIGIP_BINDING_TRANSPORT_HPP

#include "call.hpp"
#include "secret.hpp"
#include "../../c/bigip/transport.h"

#include <cstddef>
#include <cstdint>
#include <exception>
#include <initializer_list>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

/**
 * @file
 * Transport layer: the iControl REST driver that you write with your own HTTP client.
 * transport::Connection in control.hpp has the other connections.
 */

namespace bigip {

/**
 * iControl REST request for Exchange::send(). The views are valid only during the call. The body can
 * contain the value of a secret, so do not write it to a log.
 */
struct RestMessage {
    std::string_view method; /**< HTTP method, such as `GET`. */
    std::string_view target; /**< Path and query, without the host. */
    std::vector<std::pair<std::string_view, std::string_view>> headers; /**< Headers. They have no credentials. */
    std::string_view body; /**< Body. It is empty for a read. */
};

/** Answer of a device that Exchange::send() returns. */
struct RestAnswer {
    std::uint16_t status; /**< HTTP status, from 100 to 999. */
    std::vector<std::pair<std::string, std::string>> headers = {}; /**< Headers. A name can occur more than once. */
    std::string body = {}; /**< Original bytes of the body. */
};

/**
 * iControl REST driver that you write with your own HTTP client. Make a subclass, and give it to
 * transport::Connection::exchange(). The library makes each request, and decodes and checks each answer. If more
 * than one thread uses the driver, it must permit this. See @ref cpp_driver_example.
 */
class Exchange {
public:
    virtual ~Exchange() = default;
    /**
     * Sends one request one time, and returns the answer with any status. Add the credentials and a
     * time limit, and do not follow a redirect.
     *
     * If this throws an exception, the library reports that the result is not known. Use
     * std::rethrow_if_nested() to get the exception from the error of the request.
     */
    virtual RestAnswer send(const RestMessage &request) = 0;
    /**
     * True if send() verifies the certificate of the appliance. The library sends a request with a
     * secret only through a driver that does, because another host could read it. The library reads
     * this when it makes the driver.
     */
    virtual bool verifies_tls() const { return false; }
};

namespace detail {
using ExchangeHandle = std::unique_ptr<const bigip_exchange, decltype(&bigip_exchange_free)>;

inline std::string_view view(bigip_bytes bytes) {
    return bytes.length ? std::string_view(reinterpret_cast<const char *>(bytes.data), bytes.length) : std::string_view{};
}

inline bool call_exchange(void *context, const bigip_rest_message *native, bigip_rest_answer *output) noexcept {
    try {
        RestMessage request{native->method, native->target, {}, view(native->body)};
        for (std::size_t i = 0; i < native->header_count; ++i) {
            request.headers.emplace_back(view(native->headers[i].name), view(native->headers[i].value));
        }
        const auto answer = (*static_cast<const std::shared_ptr<Exchange> *>(context))->send(request);
        bool valid = bigip_rest_answer_set_status(output, answer.status) &&
                     bigip_rest_answer_add_body(output, answer.body.data(), answer.body.size());
        for (const auto &[name, value] : answer.headers) {
            valid = valid && bigip_rest_answer_add_header(output, name.c_str(), value.c_str());
        }
        if (!valid) throw std::invalid_argument("The answer of the driver has an invalid status or header");
        return true;
    } catch (...) {
        callback_exception() = std::current_exception();
        return false;
    }
}

inline void free_exchange(void *context) noexcept { delete static_cast<std::shared_ptr<Exchange> *>(context); }

inline ExchangeHandle make_exchange(const std::shared_ptr<Exchange> &driver) {
    if (!driver) throw std::invalid_argument("The REST driver is null");
    auto context = std::make_unique<std::shared_ptr<Exchange>>(driver);
    ExchangeHandle handle(bigip_exchange_new(call_exchange, context.get(), free_exchange, nullptr), bigip_exchange_free);
    if (!handle) throw std::runtime_error("Cannot make the REST driver");
    static_cast<void>(context.release()); // the library frees it
    bigip_exchange_set_verifies_tls(handle.get(), driver->verifies_tls());
    return handle;
}
}

}
#endif
