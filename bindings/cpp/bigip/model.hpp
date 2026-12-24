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
#include <functional>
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
 * Model layer: endpoints, monitor policies and the identity of an object. It does not connect to a device.
 */

namespace bigip {

using IPv4Address = std::array<std::uint8_t, 4>; /**< IPv4 address in network order. */
using IPv6Address = std::array<std::uint8_t, 16>; /**< IPv6 address in network order. */

/** Port that the source names. */
struct Port {
    std::uint16_t number; /**< Zero matches all ports. */
    std::string spelling; /**< Port as the source has it. */
    /** Compares the number. The spelling does not count. */
    friend bool operator==(const Port &one, const Port &other) noexcept { return one.number == other.number; }
    friend bool operator!=(const Port &one, const Port &other) noexcept { return !(one == other); }
};

/** Parsed BIG-IP address and port. */
struct Endpoint {
    std::variant<IPv4Address, IPv6Address, std::string> address; /**< IP address or DNS name. */
    std::optional<std::string> folder; /**< Path of the folder, with its partition. */
    std::optional<std::uint32_t> route_domain; /**< Route domain. Zero is a valid one. */
    std::optional<Port> port; /**< Port, if the source has one. */
    /** Compares each part. No route domain is not route domain 0. std::hash agrees with it. */
    friend bool operator==(const Endpoint &one, const Endpoint &other) {
        return one.address == other.address && one.folder == other.folder
            && one.route_domain == other.route_domain && one.port == other.port;
    }
    friend bool operator!=(const Endpoint &one, const Endpoint &other) { return !(one == other); }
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

/**
 * Resolves the endpoint of a configured pool member. It does not connect to a device.
 * @param name Full name of the member, with its service.
 * @param address Configured address. Without one, the name has the address.
 * @return The endpoint, or std::nullopt if it does not resolve.
 */
inline std::optional<Endpoint> pool_member_endpoint(std::string_view name,
                                                    std::optional<std::string_view> address = std::nullopt) {
    const auto member = detail::managed_string(name);
    const auto configured = address ? detail::managed_string(*address) : std::string{};
    const std::unique_ptr<const bigip_endpoint, decltype(&bigip_endpoint_free)> owned(
        bigip_pool_member_endpoint(member.c_str(), address ? configured.c_str() : nullptr), bigip_endpoint_free);
    if (!owned) return std::nullopt;
    return detail::endpoint_value(*owned);
}

/** How a monitor policy uses its monitors. */
enum class MonitorMode : std::uint32_t {
    inherit = BIGIP_MONITOR_INHERIT, disabled = BIGIP_MONITOR_DISABLED,
    all_of = BIGIP_MONITOR_ALL_OF, at_least = BIGIP_MONITOR_AT_LEAST
};

/** Parsed monitor expression of a pool. */
struct MonitorPolicy {
    MonitorMode mode; /**< Use of the monitors. */
    std::optional<std::size_t> minimum; /**< Number of monitors that must succeed in mode at_least. */
    std::vector<std::string> monitors; /**< Full paths of the monitors. */
};

/**
 * Parses the `monitor` field of a pool, such as `min 1 of { /Common/tcp /Common/http }`. It does not
 * connect to a device. The text `default` gives MonitorMode::inherit.
 * @throws std::invalid_argument If the source is not valid.
 */
inline MonitorPolicy parse_monitor_policy(std::string_view source) {
    const auto terminated = detail::managed_string(source);
    char *message = nullptr;
    const std::unique_ptr<const bigip_monitor_policy, decltype(&bigip_monitor_policy_free)> policy(
        bigip_monitor_policy_parse(terminated.c_str(), &message), bigip_monitor_policy_free);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!policy) throw std::invalid_argument(error ? error.get() : "Invalid BIG-IP monitor policy");
    const auto mode = static_cast<MonitorMode>(policy->mode);
    return {mode, mode == MonitorMode::at_least ? std::optional{policy->minimum} : std::nullopt,
            {policy->monitors, policy->monitors + policy->monitor_count}};
}

/** Key of an object: its authority, its kind and its name. */
struct PlanObject {
    std::string authority; /**< Authority that owns the object. */
    std::string kind; /**< Kind in catalogue form, such as "ltm/pool". */
    std::string name; /**< Name that the authority recorded. It is usually a full path. */
};

namespace detail {

inline std::string release_text(bigip_bytes bytes) {
    return bytes.length ? std::string(reinterpret_cast<const char *>(bytes.data), bytes.length) : std::string{};
}

inline PlanObject release_object(const bigip_plan_object &object) {
    return {release_text(object.authority), release_text(object.kind), release_text(object.name)};
}

}

}
/** Hash of an endpoint, for std::unordered_map and std::unordered_set. */
template <> struct std::hash<bigip::Endpoint> {
    std::size_t operator()(const bigip::Endpoint &endpoint) const {
        std::size_t seed = endpoint.address.index();
        const auto mix = [&seed](std::size_t value) { seed ^= value + 0x9e3779b9U + (seed << 6) + (seed >> 2); };
        if (const auto *name = std::get_if<std::string>(&endpoint.address)) {
            mix(std::hash<std::string>{}(*name));
        } else if (const auto *ipv4 = std::get_if<bigip::IPv4Address>(&endpoint.address)) {
            for (const auto octet : *ipv4) mix(octet);
        } else {
            for (const auto octet : std::get<bigip::IPv6Address>(endpoint.address)) mix(octet);
        }
        mix(std::hash<std::optional<std::string>>{}(endpoint.folder));
        mix(std::hash<std::optional<std::uint32_t>>{}(endpoint.route_domain));
        mix(endpoint.port ? endpoint.port->number + std::size_t{1} : 0);
        return seed;
    }
};

#endif
