// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_HPP
#define TCL_LSP_BIGIP_BINDING_HPP

#include "../c/bigip.h"
#include "archive.hpp"
#include "profile.hpp"

#include <algorithm>
#include <array>
#include <cstdint>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <string_view>
#include <variant>

/** Native BIG-IP values and offline requests using C++17. */
namespace bigip {

using IPv4Address = std::array<std::uint8_t, 4>; /**< Network-order address bytes. */
using IPv6Address = std::array<std::uint8_t, 16>; /**< Network-order address bytes. */

/** Explicit port, including BIG-IP's wildcard spellings for port zero. */
struct Port {
    std::uint16_t number; /**< Zero for any port. */
    std::string spelling; /**< Original input spelling. */
};

/** Owned BIG-IP destination value. */
struct Endpoint {
    std::variant<IPv4Address, IPv6Address, std::string> address; /**< Binary IP or FQDN. */
    std::optional<std::string> folder; /**< Partition/folder path when supplied. */
    std::optional<std::uint32_t> route_domain; /**< Route-domain ID when supplied. */
    std::optional<Port> port; /**< Port when supplied. */
};

/**
 * Parse an endpoint using the native BIG-IP value parser.
 * @throws std::invalid_argument If the source is invalid or contains a NUL byte.
 * See the complete @ref cpp_endpoint_example "C++ endpoint example".
 */
inline Endpoint parse_endpoint(std::string_view source) {
    if (source.find('\0') != std::string_view::npos) {
        throw std::invalid_argument("BIG-IP destination contains a NUL byte");
    }
    const std::string terminated(source);
    char *message = nullptr;
    const auto *value = bigip_endpoint_parse(terminated.c_str(), &message);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    const std::unique_ptr<const bigip_endpoint, decltype(&bigip_endpoint_free)> owned(value, bigip_endpoint_free);
    if (!owned) {
        throw std::invalid_argument(error ? error.get() : "Invalid BIG-IP destination");
    }
    Endpoint endpoint;
    if (value->family == 4) {
        IPv4Address address{};
        std::copy_n(value->ip_bytes, address.size(), address.begin());
        endpoint.address = address;
    } else if (value->family == 6) {
        IPv6Address address{};
        std::copy_n(value->ip_bytes, address.size(), address.begin());
        endpoint.address = address;
    } else {
        endpoint.address = std::string(value->address);
    }
    if (value->folder) endpoint.folder = value->folder;
    if (value->has_route_domain) endpoint.route_domain = value->route_domain;
    if (value->port_spelling) endpoint.port = Port{value->port, value->port_spelling};
    return endpoint;
}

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
