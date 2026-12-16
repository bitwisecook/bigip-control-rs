// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_HPP
#define TCL_LSP_BIGIP_BINDING_HPP

#include "../c/bigip.h"
#include "archive.hpp"
#include "declared.hpp"
#include "profile.hpp"
#include "secrets.hpp"
#include "tmsh.hpp"

#include <algorithm>
#include <array>
#include <cstdint>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <string_view>
#include <variant>

/**
 * C++17 interface to the BIG-IP library. Each result owns its data. A string argument with a NUL
 * byte throws std::invalid_argument, and a failed read throws std::runtime_error.
 */
namespace bigip {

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

/** One configured member of a pool. */
struct PoolMember {
    std::string name; /**< Full name of the member. */
    std::optional<Endpoint> endpoint; /**< Empty if the driver cannot resolve the address. */
};

/** How a monitor policy uses its monitors. */
enum class MonitorMode : std::uint32_t {
    inherit = BIGIP_MONITOR_INHERIT, disabled = BIGIP_MONITOR_DISABLED,
    all_of = BIGIP_MONITOR_ALL_OF, at_least = BIGIP_MONITOR_AT_LEAST
};

/** Monitor policy of a pool. */
struct PoolMonitorPolicy {
    MonitorMode mode; /**< Use of the monitors. */
    std::optional<std::size_t> minimum; /**< Number of monitors that must succeed in mode at_least. */
    std::vector<std::string> monitors; /**< Full paths of the monitors. */
};

/** Members of a pool from one read. */
struct PoolMembers {
    ReadState state; /**< Examine the state first, because an unknown pool also has no entries. */
    std::optional<std::string> revision; /**< Revision, if the state has one. */
    std::vector<PoolMember> entries; /**< Members, in the order that the driver returns. */
    std::optional<PoolMonitorPolicy> monitor_policy; /**< Set only by ReadSession::pool_configuration(). */
};

namespace detail {
template <typename Read>
PoolMembers read_pool(const bigip_session *session, std::string_view pool, Read read) {
    const auto path = detail::managed_string(pool);
    char *message = nullptr;
    const NativeCall call;
    const auto *raw = read(session, path.c_str(), &message);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    const std::unique_ptr<const bigip_pool_members, decltype(&bigip_pool_members_free)> owned(
        raw, bigip_pool_members_free);
    if (!owned) call.fail(std::runtime_error(error ? error.get() : "Cannot read BIG-IP pool members"));
    PoolMembers result{static_cast<ReadState>(bigip_pool_members_state(raw)), std::nullopt, {}, std::nullopt};
    if (const auto *revision = bigip_pool_members_revision(raw)) result.revision = revision;
    const auto count = bigip_pool_members_count(raw);
    result.entries.reserve(count);
    for (std::size_t index = 0; index < count; ++index) {
        bigip_pool_member member{};
        if (!bigip_pool_members_at(raw, index, &member)) {
            throw std::runtime_error("Cannot decode BIG-IP pool member");
        }
        result.entries.push_back({member.name,
            member.endpoint ? std::optional{detail::endpoint_value(*member.endpoint)} : std::nullopt});
    }
    bigip_pool_policy policy{};
    if (bigip_pool_monitor_policy(raw, &policy)) {
        const auto mode = static_cast<MonitorMode>(policy.mode);
        PoolMonitorPolicy decoded{mode, std::nullopt, {}};
        if (mode == MonitorMode::at_least) decoded.minimum = policy.minimum;
        decoded.monitors.reserve(policy.monitor_count);
        for (std::size_t index = 0; index < policy.monitor_count; ++index) {
            const auto *monitor = bigip_pool_monitor_at(raw, index);
            if (!monitor) throw std::runtime_error("Cannot decode BIG-IP pool monitor");
            decoded.monitors.emplace_back(monitor);
        }
        result.monitor_policy = std::move(decoded);
    }
    return result;
}
}

inline PoolMembers ReadSession::pool_members(std::string_view pool) const {
    return detail::read_pool(session_.get(), pool, bigip_session_pool_members);
}

inline PoolMembers ReadSession::pool_configuration(std::string_view pool) const {
    return detail::read_pool(session_.get(), pool, bigip_session_pool_configuration);
}

/** Fields of a virtual server. */
struct VirtualReadback {
    Endpoint destination; /**< @anchor virtual_destination_cpp Address and port of the listener. */
    std::optional<std::string> pool; /**< @anchor virtual_pool_cpp Full path of the default pool, if there is one. */
    std::vector<std::string> rules; /**< @anchor virtual_rules_cpp Full paths of the iRules, in attachment order. */
};

/** Configuration of a virtual server from one read. */
struct VirtualRead {
    ReadState state; /**< Examine it before you use the other fields. */
    std::optional<std::string> revision; /**< Revision, if the state has one. */
    std::optional<VirtualReadback> configuration; /**< Set only if the driver established all the fields. */
};

inline VirtualRead ReadSession::virtual_configuration(std::string_view name) const {
    const auto path = detail::managed_string(name);
    char *message = nullptr;
    const detail::NativeCall call;
    const auto *raw = bigip_session_virtual_configuration(session_.get(), path.c_str(), &message);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    const std::unique_ptr<const bigip_virtual_read, decltype(&bigip_virtual_read_free)> owned(
        raw, bigip_virtual_read_free);
    if (!owned) call.fail(std::runtime_error(error ? error.get() : "Cannot read BIG-IP virtual configuration"));
    VirtualRead result{static_cast<ReadState>(bigip_virtual_read_state(raw)), std::nullopt, std::nullopt};
    if (const auto *revision = bigip_virtual_read_revision(raw)) result.revision = revision;
    bigip_virtual_configuration fields{};
    if (bigip_virtual_read_configuration(raw, &fields)) {
        VirtualReadback value{detail::endpoint_value(*fields.destination), std::nullopt, {}};
        if (fields.pool) value.pool = fields.pool;
        value.rules.reserve(fields.rule_count);
        for (std::size_t index = 0; index < fields.rule_count; ++index) {
            value.rules.emplace_back(bigip_virtual_read_rule_at(raw, index));
        }
        result.configuration = std::move(value);
    }
    return result;
}

/** Configured timing of a monitor. */
struct MonitorTiming {
    std::uint64_t interval; /**< Time between probes, in seconds. */
    std::uint64_t timeout; /**< Time without a good reply before the monitor fails, in seconds. */
};

/** Timing of a monitor from one read. */
struct MonitorRead {
    ReadState state; /**< Examine it before you use the other fields. */
    std::optional<std::string> revision; /**< Revision, if the state has one. */
    std::optional<MonitorTiming> timing; /**< Set only if the driver established the two values. */
};

inline MonitorRead ReadSession::monitor_timing(std::string_view monitor) const {
    const auto path = detail::managed_string(monitor);
    char *message = nullptr;
    const detail::NativeCall call;
    const auto *raw = bigip_session_monitor_timing(session_.get(), path.c_str(), &message);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    const std::unique_ptr<const bigip_monitor_read, decltype(&bigip_monitor_read_free)> owned(
        raw, bigip_monitor_read_free);
    if (!owned) call.fail(std::runtime_error(error ? error.get() : "Cannot read BIG-IP monitor timing"));
    MonitorRead result{static_cast<ReadState>(bigip_monitor_read_state(raw)), std::nullopt, std::nullopt};
    if (const auto *revision = bigip_monitor_read_revision(raw)) result.revision = revision;
    bigip_monitor_timing timing{};
    if (bigip_monitor_read_timing(raw, &timing)) result.timing = MonitorTiming{timing.interval, timing.timeout};
    return result;
}

/** IP address with an optional route domain and port. */
struct ConnectionEndpoint {
    std::variant<IPv4Address, IPv6Address> ip; /**< IP address in network order. */
    std::optional<std::uint32_t> route_domain; /**< Route domain, if the device reported it. */
    std::optional<std::uint16_t> port; /**< Port, if the device reported it. */
};

/** Traffic counters of one leg. The device is the receiver and the sender. */
struct LegCounters {
    std::optional<std::uint64_t> bytes_received; /**< Bytes received. */
    std::optional<std::uint64_t> bytes_sent; /**< Bytes sent. */
    std::optional<std::uint64_t> packets_received; /**< Packets received. */
    std::optional<std::uint64_t> packets_sent; /**< Packets sent. */
};

/** One client flow. */
struct Connection {
    ConnectionEndpoint client; /**< Client. */
    ConnectionEndpoint listener; /**< Listener to which the client connected. */
    std::optional<ConnectionEndpoint> appliance; /**< Source on the server side, if there is one. */
    std::optional<ConnectionEndpoint> origin; /**< Server, if there is one. */
    LegCounters client_leg; /**< Counters between the client and the device. */
    LegCounters origin_leg; /**< Counters between the device and the server. */
    std::optional<std::uint8_t> ip_protocol; /**< IP protocol number, such as 6 for TCP. */
    std::optional<std::uint64_t> idle_seconds; /**< Time without traffic, in seconds. */
    std::optional<std::uint64_t> tmm; /**< Index of the TMM (Traffic Management Microkernel). */
    std::optional<std::string> slot; /**< Slot of the device, if it reported one. */
};

/** Connections to one listener port. */
struct ConnectionTable {
    std::uint16_t listener_port; /**< Listener port. */
    std::vector<Connection> connections; /**< Connections that the device reported. */
    std::optional<std::string> warning; /**< Warning from the device, if there is one. */
};

/** Connections and the device that they came from. */
struct ConnectionSample {
    DeviceIdentity device; /**< Device that the connections came from. */
    ConnectionTable table; /**< Connections to the listener port. */
};

/** Failed connection read. */
class ConnectionReadError : public std::runtime_error {
public:
    /** Makes an error from a BIGIP_READ_* status and a message. */
    ConnectionReadError(bigip_read_status code, const char *message) : std::runtime_error(message), code_(code) {}
    /** Returns the BIGIP_READ_* status. */
    bigip_read_status code() const noexcept { return code_; }

private:
    bigip_read_status code_;
};

namespace detail {
inline ConnectionEndpoint connection_endpoint(const bigip_connection_endpoint &native) {
    ConnectionEndpoint endpoint{
        {}, native.has_route_domain ? std::optional{native.route_domain} : std::nullopt,
        native.has_port ? std::optional{native.port} : std::nullopt
    };
    if (native.family == 4) {
        std::copy_n(native.ip_bytes, 4, std::get<IPv4Address>(endpoint.ip).begin());
    } else {
        IPv6Address ip;
        std::copy_n(native.ip_bytes, ip.size(), ip.begin());
        endpoint.ip = ip;
    }
    return endpoint;
}

inline LegCounters leg_counters(const bigip_leg_counters &leg) {
    return {counter(leg.bytes_received), counter(leg.bytes_sent),
        counter(leg.packets_received), counter(leg.packets_sent)};
}

inline Connection own_connection(const bigip_connection_row &row) {
    const auto optional_endpoint = [](const bigip_connection_endpoint &endpoint) -> std::optional<ConnectionEndpoint> {
        if (endpoint.family == 0) return std::nullopt;
        return connection_endpoint(endpoint);
    };
    return {connection_endpoint(row.client), connection_endpoint(row.listener),
        optional_endpoint(row.appliance), optional_endpoint(row.origin),
        leg_counters(row.client_leg), leg_counters(row.origin_leg),
        row.ip_protocol.present ? std::optional{static_cast<std::uint8_t>(row.ip_protocol.value)} : std::nullopt,
        counter(row.idle_seconds), counter(row.tmm),
        row.has_slot ? std::optional{read_text(row.slot)} : std::nullopt};
}
}

inline ConnectionSample ReadSession::sample_connections(std::uint16_t listener_port) const {
    const detail::NativeCall call;
    bigip_read_status status = BIGIP_READ_DRIVER_ERROR;
    char *message = nullptr;
    const std::unique_ptr<const bigip_connection_sample, decltype(&bigip_connection_sample_free)> sample(
        bigip_session_sample_connections(session_.get(), listener_port, &status, &message),
        bigip_connection_sample_free);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!sample) call.fail(ConnectionReadError(status, error ? error.get() : "Cannot sample BIG-IP connections"));
    bigip_connection_info info{};
    if (!bigip_connection_sample_info(sample.get(), &info)) throw std::logic_error("Missing connection sample");
    ConnectionSample result{
        {detail::read_text(info.device.member), detail::read_text(info.device.version), detail::read_text(info.device.build)},
        {info.listener_port, {}, info.has_warning ? std::optional{detail::read_text(info.warning)} : std::nullopt}
    };
    result.table.connections.reserve(info.count);
    for (std::size_t i = 0; i < info.count; ++i) {
        bigip_connection_row row{};
        if (!bigip_connection_sample_row(sample.get(), i, &row)) throw std::logic_error("Invalid BIG-IP connection index");
        result.table.connections.push_back(detail::own_connection(row));
    }
    return result;
}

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
