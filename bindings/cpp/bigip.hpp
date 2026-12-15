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
    return detail::endpoint_value(*value);
}

/** A configured pool member, including unresolved endpoint addresses. */
struct PoolMember {
    std::string name; /**< Qualified member path. */
    std::optional<Endpoint> endpoint; /**< Resolved endpoint, when available. */
};

/** Selection mode of a configured pool monitor policy. */
enum class MonitorMode : std::uint32_t {
    inherit = BIGIP_MONITOR_INHERIT, disabled = BIGIP_MONITOR_DISABLED,
    all_of = BIGIP_MONITOR_ALL_OF, at_least = BIGIP_MONITOR_AT_LEAST
};

/** Configured monitor expression with its qualified paths. */
struct PoolMonitorPolicy {
    MonitorMode mode; /**< How the policy selects monitors. */
    std::optional<std::size_t> minimum; /**< Quorum when the mode is at_least. */
    std::vector<std::string> monitors; /**< Qualified monitor paths in configured order. */
};

/** Owned members and the state established by the read. */
struct PoolMembers {
    ReadState state; /**< Availability, including a verified empty list. */
    std::optional<std::string> revision; /**< Revision of a present or versioned absent result. */
    std::vector<PoolMember> entries; /**< Configured member order as returned by the driver. */
    std::optional<PoolMonitorPolicy> monitor_policy; /**< Filled by an established combined read. */
};

namespace detail {
template <typename Read>
PoolMembers read_pool(const bigip_session *session, std::string_view pool, Read read) {
    const auto path = detail::managed_string(pool);
    char *message = nullptr;
    const auto *raw = read(session, path.c_str(), &message);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    const std::unique_ptr<const bigip_pool_members, decltype(&bigip_pool_members_free)> owned(
        raw, bigip_pool_members_free);
    if (!owned) throw std::runtime_error(error ? error.get() : "Cannot read BIG-IP pool members");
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

/** Virtual configuration established by one managed read. */
struct VirtualConfiguration {
    Endpoint destination; /**< @anchor virtual_destination_cpp Configured listener. */
    std::optional<std::string> pool; /**< @anchor virtual_pool_cpp Qualified default pool path when configured. */
    std::vector<std::string> rules; /**< @anchor virtual_rules_cpp Qualified iRule paths in attachment order. */
};

/** Owned virtual configuration observation. */
struct VirtualRead {
    ReadState state; /**< Availability established by the driver. */
    std::optional<std::string> revision; /**< Revision when available. */
    std::optional<VirtualConfiguration> configuration; /**< Present when all fields are established. */
};

inline VirtualRead ReadSession::virtual_configuration(std::string_view name) const {
    const auto path = detail::managed_string(name);
    char *message = nullptr;
    const auto *raw = bigip_session_virtual_configuration(session_.get(), path.c_str(), &message);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    const std::unique_ptr<const bigip_virtual_read, decltype(&bigip_virtual_read_free)> owned(
        raw, bigip_virtual_read_free);
    if (!owned) throw std::runtime_error(error ? error.get() : "Cannot read BIG-IP virtual configuration");
    VirtualRead result{static_cast<ReadState>(bigip_virtual_read_state(raw)), std::nullopt, std::nullopt};
    if (const auto *revision = bigip_virtual_read_revision(raw)) result.revision = revision;
    bigip_virtual_configuration fields{};
    if (bigip_virtual_read_configuration(raw, &fields)) {
        VirtualConfiguration value{detail::endpoint_value(*fields.destination), std::nullopt, {}};
        if (fields.pool) value.pool = fields.pool;
        value.rules.reserve(fields.rule_count);
        for (std::size_t index = 0; index < fields.rule_count; ++index) {
            value.rules.emplace_back(bigip_virtual_read_rule_at(raw, index));
        }
        result.configuration = std::move(value);
    }
    return result;
}

/** Configured probe timing in seconds. */
struct MonitorTiming {
    std::uint64_t interval; /**< Probe interval. */
    std::uint64_t timeout; /**< Failure timeout. */
};

/** Owned timing observation with explicit availability and revision. */
struct MonitorRead {
    ReadState state; /**< Availability established by the read. */
    std::optional<std::string> revision; /**< Revision when available. */
    std::optional<MonitorTiming> timing; /**< Present only if both durations are established. */
};

inline MonitorRead ReadSession::monitor_timing(std::string_view monitor) const {
    const auto path = detail::managed_string(monitor);
    char *message = nullptr;
    const auto *raw = bigip_session_monitor_timing(session_.get(), path.c_str(), &message);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    const std::unique_ptr<const bigip_monitor_read, decltype(&bigip_monitor_read_free)> owned(
        raw, bigip_monitor_read_free);
    if (!owned) throw std::runtime_error(error ? error.get() : "Cannot read BIG-IP monitor timing");
    MonitorRead result{static_cast<ReadState>(bigip_monitor_read_state(raw)), std::nullopt, std::nullopt};
    if (const auto *revision = bigip_monitor_read_revision(raw)) result.revision = revision;
    bigip_monitor_timing timing{};
    if (bigip_monitor_read_timing(raw, &timing)) result.timing = MonitorTiming{timing.interval, timing.timeout};
    return result;
}

/** A network endpoint with optional BIG-IP scope and service. */
struct ConnectionEndpoint {
    std::variant<IPv4Address, IPv6Address> ip; /**< Network-order address bytes. */
    std::optional<std::uint32_t> route_domain; /**< Route domain when reported. */
    std::optional<std::uint16_t> port; /**< TCP or UDP port when reported. */
};

/** Counters relative to the appliance on one leg. */
struct LegCounters {
    std::optional<std::uint64_t> bytes_received; /**< Incoming bytes. */
    std::optional<std::uint64_t> bytes_sent; /**< Outgoing bytes. */
    std::optional<std::uint64_t> packets_received; /**< Incoming packets. */
    std::optional<std::uint64_t> packets_sent; /**< Outgoing packets. */
};

/** One client-side connection and its optional origin-side endpoints. */
struct Connection {
    ConnectionEndpoint client; /**< External client. */
    ConnectionEndpoint listener; /**< Appliance listener. */
    std::optional<ConnectionEndpoint> appliance; /**< Appliance source on the origin leg. */
    std::optional<ConnectionEndpoint> origin; /**< Backend endpoint. */
    LegCounters client_leg; /**< Client-facing counters. */
    LegCounters origin_leg; /**< Origin-facing counters. */
    std::optional<std::uint8_t> ip_protocol; /**< IP protocol number. */
    std::optional<std::uint64_t> idle_seconds; /**< Idle time in seconds. */
    std::optional<std::uint64_t> tmm; /**< Traffic management microkernel index. */
    std::optional<std::string> slot; /**< Appliance slot. */
};

/** Connection table for one listener port. */
struct ConnectionTable {
    std::uint16_t listener_port; /**< Requested listener port. */
    std::vector<Connection> connections; /**< Connection rows. */
    std::optional<std::string> warning; /**< Appliance warning when reported. */
};

/** Owned table and verified appliance identity from one read. */
struct ConnectionSample {
    DeviceIdentity device; /**< Verified local member and software. */
    ConnectionTable table; /**< Connection table for the requested listener. */
};

/** A connection-table read failed. */
class ConnectionReadError : public std::runtime_error {
public:
    /** Construct a failed read with a driver classification. */
    ConnectionReadError(bigip_read_status code, const char *message) : std::runtime_error(message), code_(code) {}
    /** Return the BIGIP_READ_* status. */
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
    bigip_read_status status = BIGIP_READ_DRIVER_ERROR;
    char *message = nullptr;
    const std::unique_ptr<const bigip_connection_sample, decltype(&bigip_connection_sample_free)> sample(
        bigip_session_sample_connections(session_.get(), listener_port, &status, &message),
        bigip_connection_sample_free);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!sample) throw ConnectionReadError(status, error ? error.get() : "Cannot sample BIG-IP connections");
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
