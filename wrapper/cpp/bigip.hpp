// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_HPP
#define TCL_LSP_BIGIP_BINDING_HPP

#include "../c/bigip.h"

#include <memory>
#include <stdexcept>
#include <string>
#include <string_view>

/** Offline BIG-IP requests using C++17. */
namespace bigip {

/**
 * Execute a version 1 request and return its complete JSON envelope.
 * @param request UTF-8 request as a JSON object.
 * @param executable Executable path or nullptr to use bigip-control-bridge from PATH.
 * @return Owned response string. An operation rejection is in its error member.
 * @throws std::invalid_argument If the request contains a NUL byte.
 * @throws std::runtime_error If the process or response fails.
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
