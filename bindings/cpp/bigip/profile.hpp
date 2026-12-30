// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_PROFILE_HPP
#define TCL_LSP_BIGIP_BINDING_PROFILE_HPP

#include "control.hpp"
#include "../../c/bigip/profile.h"

#include <algorithm>
#include <array>
#include <chrono>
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
 * Profile service: iRule timing and samples of the connection table.
 */

namespace bigip {

/** Counters of one event and priority. An empty counter is one that the device did not report. */
struct EventTiming {
    std::string event; /**< Event name. */
    std::optional<std::uint64_t> priority; /**< Handler priority. */
    std::optional<std::uint64_t> executions; /**< All runs. */
    std::optional<std::uint64_t> failures; /**< Failed runs. */
    std::optional<std::uint64_t> aborts; /**< Aborted runs. */
    std::optional<std::uint64_t> min_cycles; /**< Minimum CPU cycles per run. */
    std::optional<std::uint64_t> avg_cycles; /**< Average CPU cycles per run. */
    std::optional<std::uint64_t> max_cycles; /**< Maximum CPU cycles per run. */
};

/** Timing counters of one iRule. */
struct RuleTiming {
    std::string path; /**< Full path of the iRule. */
    std::optional<std::uint64_t> generation; /**< Configuration generation, if the device reported it. */
    std::vector<EventTiming> events; /**< One entry for each event and priority. */
    std::optional<std::string> warning = std::nullopt; /**< Warning from the device, if there is one. */
};

/** Identity of the device of a timing sample. */
using TimingDevice = DeviceIdentity;

/** Timing counters and the device that they came from. */
struct TimingSample {
    TimingDevice device; /**< Device that the counters came from. */
    RuleTiming timing; /**< Counters of the iRule. */
};

namespace detail {
inline std::optional<std::uint64_t> counter(bigip_optional_counter raw) {
    return raw.present ? std::optional{raw.value} : std::nullopt;
}

inline RuleTiming own_rule_timing(const bigip_rule_timing *native) {
    RuleTiming result{read_text(bigip_rule_timing_path(native)), counter(bigip_rule_timing_generation(native)), {}};
    bigip_bytes warning{};
    if (bigip_rule_timing_warning(native, &warning)) result.warning = read_text(warning);
    const auto count = bigip_rule_timing_event_count(native);
    result.events.reserve(count);
    for (std::size_t index = 0; index < count; ++index) {
        bigip_timing_event row{};
        if (!bigip_rule_timing_event(native, index, &row)) {
            throw std::logic_error("Invalid BIG-IP timing row index");
        }
        result.events.push_back({read_text(row.event), counter(row.priority), counter(row.executions),
            counter(row.failures), counter(row.aborts), counter(row.min_cycles),
            counter(row.avg_cycles), counter(row.max_cycles)});
    }
    return result;
}
}

/**
 * Decodes a saved iControl REST stats reply of an iRule. Give it the original bytes, because a JSON
 * parser can lose digits of a 64-bit count. It does not connect to a device.
 * @throws std::invalid_argument If the rule or the document is not valid.
 * See @ref cpp_rule_timing_example for a full program.
 */
inline RuleTiming parse_rule_timing(std::string_view rule, std::string_view document) {
    const auto path = detail::managed_string(rule);
    char *message = nullptr;
    const std::unique_ptr<const bigip_rule_timing, decltype(&bigip_rule_timing_free)> native(
        bigip_parse_rule_timing(path.c_str(),
            {reinterpret_cast<const std::uint8_t *>(document.data()), document.size()}, &message),
        bigip_rule_timing_free);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!native) throw std::invalid_argument(error ? error.get() : "Cannot decode BIG-IP rule timing");
    return detail::own_rule_timing(native.get());
}

inline TimingSample Driver::sample_rule_timing(std::string_view rule, const RequestOptions &options) const {
    const auto path = detail::c_text(rule);
    const auto sample = detail::Raw::get<bigip_timing_sample, bigip_timing_sample_free>(
        options, [&](auto *providers, auto *call, auto **result, auto **error) {
            return bigip_driver_sample_rule_timing(driver_.get(), providers, path.c_str(), call, result, error);
        });
    bigip_timing_device device{};
    if (!bigip_timing_sample_device(sample.get(), &device)) throw std::logic_error("Missing timing device identity");
    return {{detail::read_text(device.member), detail::read_text(device.version), detail::read_text(device.build)},
        detail::own_rule_timing(bigip_timing_sample_rule(sample.get()))};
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

/** The endpoint role on the client or origin leg. */
enum class ConnectionEnd : std::uint32_t {
    client = BIGIP_CONNECTION_CLIENT,
    listener = BIGIP_CONNECTION_LISTENER,
    translated_source = BIGIP_CONNECTION_TRANSLATED_SOURCE,
    origin = BIGIP_CONNECTION_ORIGIN
};

/** Filter an endpoint by address, port, or both. A route domain requires an IP. */
struct ConnectionFilter {
    ConnectionEnd end;
    std::optional<std::variant<IPv4Address, IPv6Address>> ip;
    std::optional<std::uint32_t> route_domain;
    std::optional<std::uint16_t> port;
};

/** A conjunction of distinct endpoint-role filters and a positive row budget. */
struct ConnectionLookup {
    std::vector<ConnectionFilter> filters;
    std::size_t max_rows;
};

/** Connections and exact lookup scope from one physical member. */
struct ConnectionLookupSample {
    DeviceIdentity device;
    ConnectionLookup query;
    std::optional<std::chrono::time_point<std::chrono::system_clock, std::chrono::nanoseconds>> read_started_at;
    std::vector<Connection> connections;
    std::optional<std::string> warning;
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

inline bigip_connection_filter connection_filter(const ConnectionFilter &filter) {
    bigip_connection_filter result{};
    result.end = static_cast<std::uint32_t>(filter.end);
    if (filter.ip) {
        std::visit([&](const auto &ip) {
            result.endpoint.family = ip.size() == 4 ? 4 : 6;
            std::copy(ip.begin(), ip.end(), result.endpoint.ip_bytes);
        }, *filter.ip);
    }
    result.endpoint.has_route_domain = filter.route_domain.has_value();
    result.endpoint.route_domain = filter.route_domain.value_or(0);
    result.endpoint.has_port = filter.port.has_value();
    result.endpoint.port = filter.port.value_or(0);
    return result;
}

inline ConnectionFilter own_connection_filter(const bigip_connection_filter &filter) {
    const auto &native = filter.endpoint;
    ConnectionFilter own{static_cast<ConnectionEnd>(filter.end), std::nullopt,
        native.has_route_domain ? std::optional{native.route_domain} : std::nullopt,
        native.has_port ? std::optional{native.port} : std::nullopt};
    if (native.family != 0) own.ip = connection_endpoint(native).ip;
    return own;
}

inline std::optional<std::chrono::time_point<std::chrono::system_clock, std::chrono::nanoseconds>>
connection_read_time(const bigip_connection_lookup_info &info) {
    if (!info.has_read_started_at) return std::nullopt;
    using namespace std::chrono;
    const auto fraction = nanoseconds{info.read_started_nanoseconds};
    const auto maximum = duration_cast<seconds>(nanoseconds::max() - fraction).count();
    if (info.read_started_seconds > static_cast<std::uint64_t>(maximum)) {
        throw std::overflow_error("The BIG-IP connection read time is not representable");
    }
    const auto whole = seconds{static_cast<seconds::rep>(info.read_started_seconds)};
    return time_point<system_clock, nanoseconds>{whole + fraction};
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

inline ConnectionSample Driver::sample_connections(std::uint16_t listener_port, const RequestOptions &options) const {
    const auto sample = detail::Raw::get<bigip_connection_sample, bigip_connection_sample_free>(
        options, [&](auto *providers, auto *call, auto **result, auto **error) {
            return bigip_driver_sample_connections(driver_.get(), providers, listener_port, call, result, error);
        });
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

inline ConnectionLookupSample Driver::lookup_connections(const ConnectionLookup &query, const RequestOptions &options) const {
    std::vector<bigip_connection_filter> filters;
    filters.reserve(query.filters.size());
    for (const auto &filter : query.filters) filters.push_back(detail::connection_filter(filter));
    const bigip_connection_lookup request{filters.data(), filters.size(), query.max_rows};
    const auto sample = detail::Raw::get<bigip_connection_lookup_sample, bigip_connection_lookup_sample_free>(
        options, [&](auto *providers, auto *call, auto **result, auto **error) {
            return bigip_driver_lookup_connections(driver_.get(), providers, &request, call, result, error);
        });
    bigip_connection_lookup_info info{};
    if (!bigip_connection_lookup_sample_info(sample.get(), &info)) {
        throw std::logic_error("Missing connection lookup sample");
    }
    ConnectionLookupSample result{
        {detail::read_text(info.device.member), detail::read_text(info.device.version), detail::read_text(info.device.build)},
        {{}, info.max_rows},
        detail::connection_read_time(info),
        {},
        info.has_warning ? std::optional{detail::read_text(info.warning)} : std::nullopt
    };
    result.query.filters.reserve(info.filter_count);
    for (std::size_t i = 0; i < info.filter_count; ++i) {
        bigip_connection_filter filter{};
        if (!bigip_connection_lookup_sample_filter(sample.get(), i, &filter)) {
            throw std::logic_error("Invalid BIG-IP connection filter index");
        }
        result.query.filters.push_back(detail::own_connection_filter(filter));
    }
    result.connections.reserve(info.count);
    for (std::size_t i = 0; i < info.count; ++i) {
        bigip_connection_row row{};
        if (!bigip_connection_lookup_sample_row(sample.get(), i, &row)) {
            throw std::logic_error("Invalid BIG-IP connection lookup row index");
        }
        result.connections.push_back(detail::own_connection(row));
    }
    return result;
}

/** The fixed BIG-IP round-robin database (RRD) datasets. */
enum class RrdDataset : std::uint32_t {
    cpu = BIGIP_RRD_CPU,
    memory = BIGIP_RRD_MEMORY,
    throughput = BIGIP_RRD_THROUGHPUT,
    connections = BIGIP_RRD_CONNECTIONS,
};

/** A bounded AVERAGE history request. */
struct RrdQuery {
    RrdDataset dataset; /**< Dataset to read. */
    std::uint64_t start; /**< Exclusive lower Unix timestamp. */
    std::uint64_t end; /**< Inclusive upper Unix timestamp. */
    std::uint32_t resolution; /**< Requested spacing in seconds. */
};

/** Values for one completed interval in column order. */
struct RrdRow {
    std::uint64_t unix_seconds; /**< End of the interval. */
    std::array<std::optional<double>, 2> values; /**< Empty when the archive has an unknown value. */
};

/** Owned history rows and source evidence from one appliance. */
struct RrdSample {
    DeviceIdentity device;
    RrdQuery query;
    std::uint64_t read_started_at_ms; /**< Unix milliseconds at the start of member verification. */
    std::array<std::string, 2> columns;
    std::optional<std::uint64_t> observed_step_seconds;
    std::vector<RrdRow> rows;
};

inline RrdSample Driver::rrd_history(const RrdQuery &query, const RequestOptions &options) const {
    const bigip_rrd_query request{static_cast<std::uint32_t>(query.dataset), query.start, query.end, query.resolution};
    const auto sample = detail::Raw::get<bigip_rrd_sample, bigip_rrd_sample_free>(
        options, [&](auto *providers, auto *call, auto **result, auto **error) {
            return bigip_driver_rrd_history(driver_.get(), providers, &request, call, result, error);
        });
    bigip_rrd_info info{};
    if (!bigip_rrd_sample_info(sample.get(), &info)) throw std::logic_error("Missing BIG-IP RRD sample");
    RrdSample result{
        {detail::read_text(info.device.member), detail::read_text(info.device.version), detail::read_text(info.device.build)},
        query, info.read_started_at_ms, {detail::read_text(info.columns[0]), detail::read_text(info.columns[1])},
        detail::counter(info.observed_step_seconds), {}
    };
    result.rows.reserve(info.count);
    for (std::size_t i = 0; i < info.count; ++i) {
        bigip_rrd_row row{};
        if (!bigip_rrd_sample_row(sample.get(), i, &row)) throw std::logic_error("Invalid BIG-IP RRD row index");
        const auto value = [](bigip_rrd_value number) -> std::optional<double> {
            return number.present ? std::optional{number.value} : std::nullopt;
        };
        result.rows.push_back({row.unix_seconds, {value(row.values[0]), value(row.values[1])}});
    }
    return result;
}

/** The pinned physical source of an original database file. */
struct RrdArchiveOrigin {
    std::string authority;
    DeviceIdentity device;
    std::string boot_id;
};

/** One source and bounded copy. */
struct RrdArchiveRequest {
    RrdDataset dataset;
    std::size_t max_bytes;
};

enum class RrdConsistency : std::uint32_t {
    unverified = BIGIP_RRD_UNVERIFIED,
    immutable_snapshot = BIGIP_RRD_IMMUTABLE_SNAPSHOT,
    coordinated_read = BIGIP_RRD_COORDINATED_READ,
};

/** The copy's observed source, consistency evidence and digest. */
struct RrdReceipt {
    RrdArchiveOrigin origin;
    RrdDataset dataset;
    RrdConsistency consistency;
    std::size_t length;
    std::string sha256;
};

/** Owns the receipt and every byte of the verified original file. */
struct RrdArchive {
    RrdReceipt receipt;
    std::vector<std::uint8_t> bytes;
};

/** Bounded output available only during the provider's copy callback. */
class RrdArchiveWriter {
public:
    RrdArchiveWriter(const RrdArchiveWriter &) = delete;
    RrdArchiveWriter &operator=(const RrdArchiveWriter &) = delete;

    bool active() const noexcept { return bigip_rrd_transfer_active(writer_); }
    bool append(const std::uint8_t *data, std::size_t count) noexcept {
        return bigip_rrd_transfer_write(writer_, {data, count});
    }

private:
    explicit RrdArchiveWriter(bigip_rrd_transfer *writer) noexcept : writer_(writer) {}
    bigip_rrd_transfer *writer_;
    friend class Device;
};

/**
 * Use the same authenticated appliance session for both methods. Check
 * cancellation during a copy and return the actual receipt from a provider
 * qualified for consistent, no-follow snapshots of the named dataset.
 */
class RrdArchiveProvider {
public:
    virtual ~RrdArchiveProvider() = default;
    virtual RrdArchiveOrigin origin() = 0;
    virtual RrdReceipt copy(const RrdArchiveOrigin &expected, const RrdArchiveRequest &request,
                            RrdArchiveWriter &writer) = 0;
};

namespace detail {
inline bigip_bytes rrd_text(std::string_view text) noexcept {
    return {reinterpret_cast<const std::uint8_t *>(text.data()), text.size()};
}

inline bigip_rrd_origin rrd_origin(const RrdArchiveOrigin &origin) noexcept {
    return {rrd_text(origin.authority),
            {rrd_text(origin.device.member), rrd_text(origin.device.version), rrd_text(origin.device.build)},
            rrd_text(origin.boot_id)};
}

inline RrdArchiveOrigin rrd_origin(const bigip_rrd_origin &origin) {
    return {read_text(origin.authority),
            {read_text(origin.device.member), read_text(origin.device.version), read_text(origin.device.build)},
            read_text(origin.boot_id)};
}
}

inline RrdArchive Device::rrd_archive(const RrdArchiveOrigin &expected, const RrdArchiveRequest &request,
                                     RrdArchiveProvider &provider, const Call &call) const {
    const auto origin = detail::rrd_origin(expected);
    const bigip_rrd_provider callbacks{
        &provider,
        [](void *context, bigip_rrd_origin_answer *answer) noexcept {
            try {
                const auto found = static_cast<RrdArchiveProvider *>(context)->origin();
                const auto observed = detail::rrd_origin(found);
                return bigip_rrd_origin_set(answer, &observed);
            } catch (...) {
                detail::callback_exception() = std::current_exception();
                return false;
            }
        },
        [](void *context, const bigip_rrd_origin *source, bigip_rrd_dataset dataset, std::size_t limit,
           bigip_rrd_transfer *transfer) noexcept {
            try {
                RrdArchiveWriter writer(transfer);
                const auto found = static_cast<RrdArchiveProvider *>(context)->copy(
                    detail::rrd_origin(*source), {static_cast<RrdDataset>(dataset), limit}, writer);
                const bigip_rrd_receipt receipt{
                    detail::rrd_origin(found.origin), static_cast<bigip_rrd_dataset>(found.dataset),
                    static_cast<bigip_rrd_consistency>(found.consistency), found.length, detail::rrd_text(found.sha256)
                };
                return bigip_rrd_transfer_finish(transfer, &receipt);
            } catch (...) {
                detail::callback_exception() = std::current_exception();
                return false;
            }
        }
    };
    bigip_rrd_archive *archive = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_device_rrd_archive(device_.get(), &origin, static_cast<bigip_rrd_dataset>(request.dataset),
                                        request.max_bytes, &callbacks, call.native(), &archive, error);
    });
    const auto owned = std::unique_ptr<bigip_rrd_archive, decltype(&bigip_rrd_archive_free)>(
        archive, bigip_rrd_archive_free);
    bigip_rrd_receipt receipt{};
    if (!bigip_rrd_archive_receipt(owned.get(), &receipt)) throw std::logic_error("Missing BIG-IP RRD receipt");
    const auto bytes = bigip_rrd_archive_bytes(owned.get());
    return {{detail::rrd_origin(receipt.origin), static_cast<RrdDataset>(receipt.dataset),
             static_cast<RrdConsistency>(receipt.consistency), receipt.length, detail::read_text(receipt.sha256)},
            std::vector<std::uint8_t>(bytes.data, bytes.data + bytes.length)};
}

}
#endif
