// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_HPP
#define TCL_LSP_BIGIP_BINDING_HPP

#include "../c/bigip.h"
#include "bigip/call.hpp"
#include "bigip/model.hpp"
#include "bigip/secret.hpp"
#include "bigip/transport.hpp"
#include "bigip/driver.hpp"
#include "bigip/adaptor.hpp"
#include "bigip/control.hpp"
#include "bigip/profile.hpp"
#include "bigip/application.hpp"
#include "bigip/estate.hpp"

#include <memory>
#include <stdexcept>
#include <string>
#include <string_view>

/**
 * C++17 interface to the BIG-IP library. Each result owns its data. A string argument with a NUL
 * byte throws std::invalid_argument, and a failed read throws std::runtime_error.
 */
namespace bigip {

/**
 * Runs one request of the binding protocol in a bigip-control-bridge process.
 * @param request JSON request for protocol version 1.
 * @param executable Path or name of the program. nullptr finds bigip-control-bridge in PATH.
 * @return JSON reply. If the bridge rejected the operation, the reply contains the error.
 * @throws std::invalid_argument If the request contains a NUL byte.
 * @throws std::runtime_error If the process fails or its reply is not readable.
 */
inline std::string invoke(std::string_view request, const char *executable = nullptr) {
    if (request.find('\0') != std::string_view::npos) {
        throw std::invalid_argument("BIG-IP request contains a NUL byte");
    }
    const std::string terminated(request);
    char *response = nullptr;
    const auto status = bigip_invoke(executable, terminated.c_str(), &response);
    const std::unique_ptr<char, decltype(&bigip_free)> owned(response, bigip_free);
    if (status != BIGIP_OK) {
        throw std::runtime_error("BIG-IP transport error " + std::to_string(status));
    }
    return std::string(owned.get());
}

}
#endif
