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

/** An IP address with its route domain, such as `10.0.0.1%5`. */
struct Address {
    std::variant<IPv4Address, IPv6Address> ip; /**< The bytes of the address. */
    std::optional<std::uint32_t> route_domain; /**< Without one, the default route domain of the partition. */
    friend bool operator==(const Address &one, const Address &other) {
        return one.ip == other.ip && one.route_domain == other.route_domain;
    }
    friend bool operator!=(const Address &one, const Address &other) { return !(one == other); }
};

/** An address and the length of its prefix, such as `10.0.0.0%5/8`. It keeps the bits of a host. */
struct Network {
    Address address; /**< The address. */
    unsigned prefix; /**< Number of fixed bits. */
    /**
     * True if the text has no length, such as `10.0.0.1` or `any`. BIG-IP keeps `10.0.0.1` and
     * `10.0.0.1/32` as two entries of a list, so they are not equal.
     */
    bool bare = false;
    /** True if an address is in the network. The route domains do not count. */
    bool contains(const Address &other) const {
        if (address.ip.index() != other.ip.index()) return false;
        const auto same = [this](const auto &mine, const auto &theirs) {
            for (std::size_t bit = 0; bit < prefix && bit < mine.size() * 8; ++bit) {
                if (((mine[bit / 8] ^ theirs[bit / 8]) >> (7 - bit % 8)) & 1) return false;
            }
            return true;
        };
        if (const auto *ipv4 = std::get_if<IPv4Address>(&address.ip)) return same(*ipv4, std::get<IPv4Address>(other.ip));
        return same(std::get<IPv6Address>(address.ip), std::get<IPv6Address>(other.ip));
    }
    friend bool operator==(const Network &one, const Network &other) {
        return one.address == other.address && one.prefix == other.prefix && one.bare == other.bare;
    }
    friend bool operator!=(const Network &one, const Network &other) { return !(one == other); }
};

/** Where a monitor sends its probes, such as `*:80` or `192.0.2.5:*`. */
struct ProbeTarget {
    std::optional<Address> address; /**< Without one, the address of the member or the node that uses the monitor. */
    std::optional<std::uint16_t> port; /**< Without one, the port of the member. */
    /** True if the text has no port, such as `*` for a monitor of the type `icmp`. */
    bool bare = false;
    friend bool operator==(const ProbeTarget &one, const ProbeTarget &other) {
        return one.address == other.address && one.port == other.port && one.bare == other.bare;
    }
    friend bool operator!=(const ProbeTarget &one, const ProbeTarget &other) { return !(one == other); }
};

namespace detail {
inline bool starts_with(std::string_view text, std::string_view start) { return text.substr(0, start.size()) == start; }

inline std::string route_domain_text(const std::optional<std::uint32_t> &route_domain) {
    return route_domain ? "%" + std::to_string(*route_domain) : std::string();
}
}

/**
 * Parses an address in the syntax of the BIG-IP. `any` and `any6` are the addresses with only zeros.
 * It does not use DNS.
 * @throws std::invalid_argument If the text is not an address.
 */
inline Address parse_address(std::string_view source) {
    std::string text(source);
    if (detail::starts_with(source, "any6")) {
        text = "::" + text.substr(4);
    } else if (detail::starts_with(source, "any")) {
        text = "0.0.0.0" + text.substr(3);
    }
    const auto endpoint = parse_endpoint(text);
    if (!endpoint.port && !endpoint.folder) {
        if (const auto *ipv4 = std::get_if<IPv4Address>(&endpoint.address)) return {*ipv4, endpoint.route_domain};
        if (const auto *ipv6 = std::get_if<IPv6Address>(&endpoint.address)) return {*ipv6, endpoint.route_domain};
    }
    throw std::invalid_argument("Not a BIG-IP address: " + std::string(source));
}

/**
 * Parses a network in the syntax of the BIG-IP. A text without a length is one address, and `any` is
 * every address.
 * @throws std::invalid_argument If the text is not a network.
 */
inline Network parse_network(std::string_view source) {
    const auto slash = source.find('/');
    const auto address = parse_address(source.substr(0, slash));
    const unsigned bits = std::holds_alternative<IPv4Address>(address.ip) ? 32 : 128;
    if (slash == std::string_view::npos) return {address, detail::starts_with(source, "any") ? 0 : bits, true};
    const auto length = source.substr(slash + 1);
    unsigned prefix = 0;
    for (const char digit : length) {
        if (digit < '0' || digit > '9' || prefix > bits) prefix = bits + 1;
        else prefix = prefix * 10 + static_cast<unsigned>(digit - '0');
    }
    if (length.empty() || prefix > bits) throw std::invalid_argument("Not a BIG-IP network: " + std::string(source));
    return {address, prefix};
}

/**
 * Parses the destination of a monitor.
 * @throws std::invalid_argument If the text is not such a destination.
 */
inline ProbeTarget parse_probe_target(std::string_view source) {
    const auto bad = [&] { return std::invalid_argument("Not the destination of a monitor: " + std::string(source)); };
    const auto leaf = source.substr(source.rfind('/') + 1);
    if (leaf == "*") return {std::nullopt, std::nullopt, true};
    const bool any = detail::starts_with(leaf, "*");
    if (!any) {
        try {
            return {parse_address(leaf), std::nullopt, true};
        } catch (const std::invalid_argument &) {
            // The text has a port.
        }
    }
    const bool six = detail::starts_with(leaf, "*.") || leaf.find(':') != leaf.rfind(':');
    const auto split = leaf.rfind(six ? '.' : ':');
    if (split == std::string_view::npos) throw bad();
    const auto host = leaf.substr(0, split), number = leaf.substr(split + 1);
    ProbeTarget target;
    if (host != "*") target.address = parse_address(host);
    if (number == "*") return target;
    unsigned port = 0;
    for (const char digit : number) {
        if (digit < '0' || digit > '9') throw bad();
        port = port * 10 + static_cast<unsigned>(digit - '0');
        if (port > 65535) throw bad();
    }
    if (number.empty()) throw bad();
    target.port = static_cast<std::uint16_t>(port);
    return target;
}

/** The text of an IPv4 address. */
inline std::string to_string(const IPv4Address &address) {
    std::string text;
    for (const auto octet : address) text += (text.empty() ? "" : ".") + std::to_string(octet);
    return text;
}

/** The shortest text of an IPv6 address, as RFC 5952 writes it. */
inline std::string to_string(const IPv6Address &address) {
    std::array<unsigned, 8> groups{};
    for (std::size_t i = 0; i < 8; ++i) groups[i] = static_cast<unsigned>(address[2 * i] << 8 | address[2 * i + 1]);
    // The longest run of two or more zeros, and the first of equal runs.
    std::size_t best = 8, length = 1;
    for (std::size_t i = 0, start = 0; i < 8; ++i) {
        if (groups[i] != 0) start = i + 1;
        else if (i + 1 - start > length) { best = start; length = i + 1 - start; }
    }
    std::string text;
    for (std::size_t i = 0; i < 8;) {
        if (i == best) {
            text += "::";
            i += length;
            continue;
        }
        if (!text.empty() && text.back() != ':') text += ':';
        bool digits = false;
        for (int shift = 12; shift >= 0; shift -= 4) {
            const auto digit = groups[i] >> shift & 0xF;
            digits = digits || digit != 0 || shift == 0;
            if (digits) text += "0123456789abcdef"[digit];
        }
        ++i;
    }
    return text;
}

/** The text in the syntax of the BIG-IP, such as `10.0.0.1%5`. */
inline std::string to_string(const Address &address) {
    return std::visit([](const auto &ip) { return to_string(ip); }, address.ip) +
           detail::route_domain_text(address.route_domain);
}

/** The text in the syntax of the BIG-IP, such as `*:80`. */
inline std::string to_string(const ProbeTarget &target) {
    const std::string host = target.address ? to_string(*target.address) : "*";
    if (target.bare) return host;
    const bool six = target.address && std::holds_alternative<IPv6Address>(target.address->ip);
    return host + (six ? "." : ":") + (target.port ? std::to_string(*target.port) : "*");
}

/** The text in the syntax of the BIG-IP, such as `10.0.0.0%5/8`. */
inline std::string to_string(const Network &network) {
    const auto *ipv4 = std::get_if<IPv4Address>(&network.address.ip);
    if (network.bare && network.prefix == (ipv4 ? 32U : 128U)) return to_string(network.address);
    const bool zeros = ipv4 ? *ipv4 == IPv4Address{} : std::get<IPv6Address>(network.address.ip) == IPv6Address{};
    if (network.bare && network.prefix == 0 && zeros) {
        return (ipv4 ? "any" : "any6") + detail::route_domain_text(network.address.route_domain);
    }
    return to_string(network.address) + "/" + std::to_string(network.prefix);
}

/** The text in the syntax of the BIG-IP, such as `/Common/192.0.2.10%5:443`. An IPv6 address has a point before the port. */
inline std::string to_string(const Endpoint &endpoint) {
    std::string text = endpoint.folder ? *endpoint.folder + "/" : std::string();
    if (const auto *ipv4 = std::get_if<IPv4Address>(&endpoint.address)) text += to_string(*ipv4);
    else if (const auto *ipv6 = std::get_if<IPv6Address>(&endpoint.address)) text += to_string(*ipv6);
    else text += std::get<std::string>(endpoint.address);
    text += detail::route_domain_text(endpoint.route_domain);
    if (endpoint.port) {
        text += std::holds_alternative<IPv6Address>(endpoint.address) ? "." : ":";
        text += std::to_string(endpoint.port->number);
    }
    return text;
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
