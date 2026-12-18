// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_CALL_HPP
#define TCL_LSP_BIGIP_BINDING_CALL_HPP

#include "../../c/bigip/call.h"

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
 * Types that all the layers use: the identity of a device, and the checks of a call to the C library.
 */

namespace bigip {

namespace detail {
inline std::string managed_string(std::string_view value) {
    if (value.find('\0') != std::string_view::npos) {
        throw std::invalid_argument("BIG-IP argument contains a NUL byte");
    }
    return std::string(value);
}

// An exception cannot go through the C library. The library calls a driver and a resolver in the
// thread of the request, so the request gets the exception from here.
inline std::exception_ptr &callback_exception() noexcept {
    thread_local std::exception_ptr exception;
    return exception;
}

/** One call of the C library. It adds the exception of a driver to the error of the call. */
class NativeCall {
public:
    NativeCall() noexcept { callback_exception() = nullptr; }
    NativeCall(const NativeCall &) = delete;
    NativeCall &operator=(const NativeCall &) = delete;

    /** The exception of a driver or a resolver of this call, or null. It clears it. */
    std::exception_ptr take() const noexcept { return std::exchange(callback_exception(), nullptr); }

    template <typename Error>
    [[noreturn]] void fail(const Error &error) const {
        const auto cause = std::exchange(callback_exception(), nullptr);
        if (!cause) throw error;
        try {
            std::rethrow_exception(cause);
        } catch (...) {
            std::throw_with_nested(error);
        }
    }
};

inline std::string read_text(bigip_bytes raw) {
    return raw.length ? std::string(reinterpret_cast<const char *>(raw.data), raw.length) : std::string{};
}
}

/** Identity of a device and its software. */
struct DeviceIdentity {
    std::string member; /**< Identity of the device. A manifest uses the same text for the writer. */
    std::string version; /**< Software version. */
    std::string build; /**< Software build. */
};

}
#endif
