// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_MODEL_HPP
#define TCL_LSP_BIGIP_BINDING_MODEL_HPP

#include "call.hpp"
#include "../../c/bigip/model.h"

#include <algorithm>
#include <array>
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
#include <variant>
#include <vector>

/**
 * @file
 * Model layer: endpoints, the kinds of objects, the identity of an object and the state of an
 * observation. It does not connect to a device.
 */

namespace bigip {

/**
 * Kind of a managed object. A read accepts the first six kinds. The other kinds occur only in an
 * estate.
 */
enum class ObjectKind : std::uint32_t {
    virtual_server = BIGIP_OBJECT_VIRTUAL, pool = BIGIP_OBJECT_POOL, monitor = BIGIP_OBJECT_MONITOR,
    rule = BIGIP_OBJECT_RULE, dns_pool = BIGIP_OBJECT_DNS_POOL, wide_ip = BIGIP_OBJECT_WIDE_IP,
    dns_server_virtual = BIGIP_OBJECT_DNS_SERVER_VIRTUAL, profile = BIGIP_OBJECT_PROFILE,
    firewall_policy = BIGIP_OBJECT_FIREWALL_POLICY, waf_policy = BIGIP_OBJECT_WAF_POLICY
};

/**
 * State of an observation. Versioned absence is absence with a revision from the authority. No
 * driver reports absence: if it does not find an object, the state is unknown or the read fails.
 */
enum class ReadState : std::uint32_t {
    invalid = BIGIP_READ_INVALID, unknown = BIGIP_READ_UNKNOWN, present = BIGIP_READ_PRESENT,
    absent = BIGIP_READ_ABSENT, versioned_absent = BIGIP_READ_VERSIONED_ABSENT
};

using IPv4Address = std::array<std::uint8_t, 4>; /**< IPv4 address in network order. */
using IPv6Address = std::array<std::uint8_t, 16>; /**< IPv6 address in network order. */

/** Port that the source names. */
struct Port {
    std::uint16_t number; /**< Zero matches all ports. */
    std::string spelling; /**< Port as the source has it. */
};

/** Parsed BIG-IP address and port. */
struct Endpoint {
    std::variant<IPv4Address, IPv6Address, std::string> address; /**< IP address or DNS name. */
    std::optional<std::string> folder; /**< Path of the folder, with its partition. */
    std::optional<std::uint32_t> route_domain; /**< Route domain. Zero is a valid one. */
    std::optional<Port> port; /**< Port, if the source has one. */
};

namespace detail {
inline Endpoint endpoint_value(const bigip_endpoint &value) {
    Endpoint endpoint;
    if (value.family == 4) {
        IPv4Address address{};
        std::copy_n(value.ip_bytes, address.size(), address.begin());
        endpoint.address = address;
    } else if (value.family == 6) {
        IPv6Address address{};
        std::copy_n(value.ip_bytes, address.size(), address.begin());
        endpoint.address = address;
    } else {
        endpoint.address = std::string(value.address);
    }
    if (value.folder) endpoint.folder = value.folder;
    if (value.has_route_domain) endpoint.route_domain = value.route_domain;
    if (value.port_spelling) endpoint.port = Port{value.port, value.port_spelling};
    return endpoint;
}
}

/**
 * Parses a BIG-IP address and port. It does not connect to a device or use DNS.
 * @throws std::invalid_argument If the source is not valid.
 * See the @ref cpp_endpoint_example "C++ endpoint example".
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
    return detail::endpoint_value(*value);
}

/** Identity of an object in an estate. */
struct PlanObject {
    std::string authority; /**< Authority that owns the object. */
    std::string partition; /**< Partition that the authority recorded. */
    ObjectKind kind; /**< Object kind. */
    std::string name; /**< Name that the authority recorded. It is usually a full path. */
};

namespace detail {

inline std::string release_text(bigip_bytes bytes) {
    return bytes.length ? std::string(reinterpret_cast<const char *>(bytes.data), bytes.length) : std::string{};
}

inline PlanObject release_object(const bigip_plan_object &object) {
    return {release_text(object.authority), release_text(object.partition), static_cast<ObjectKind>(object.kind),
            release_text(object.name)};
}

}

}
#endif
