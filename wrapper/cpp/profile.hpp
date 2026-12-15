// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_PROFILE_HPP
#define TCL_LSP_BIGIP_PROFILE_HPP

#include "archive.hpp"

namespace bigip {

/** Optional counts and CPU cycles for one event and priority. */
struct EventTiming {
    std::string event; /**< Event name. */
    std::optional<std::uint64_t> priority; /**< Handler priority. */
    std::optional<std::uint64_t> executions; /**< Total invocations. */
    std::optional<std::uint64_t> failures; /**< Failure count. */
    std::optional<std::uint64_t> aborts; /**< Abort count. */
    std::optional<std::uint64_t> min_cycles; /**< Reported minimum CPU cycles. */
    std::optional<std::uint64_t> avg_cycles; /**< Reported average CPU cycles. */
    std::optional<std::uint64_t> max_cycles; /**< Reported maximum CPU cycles. */
};

/** Owning counters from a rule stats response. */
struct RuleTiming {
    std::string path; /**< Qualified rule path. */
    std::optional<std::uint64_t> generation; /**< Optional configuration generation. */
    std::vector<EventTiming> events; /**< Event and priority rows. */
    std::optional<std::string> warning = std::nullopt; /**< Appliance warning when reported. */
};

/** Verified local appliance and running software. */
struct DeviceIdentity {
    std::string member; /**< Local appliance member. */
    std::string version; /**< Running software version. */
    std::string build; /**< Running software build. */
};

/** Device information from a timing read. */
using TimingDevice = DeviceIdentity;

/** A connected timing result that owns both the counters and device identity. */
struct TimingSample {
    TimingDevice device; /**< Device verified around the stats read. */
    RuleTiming timing; /**< Counters and optional warning. */
};

/** A failed timing read with a classified cause. */
class TimingReadError : public std::runtime_error {
public:
    /// Construct a failure with its appliance classification and message.
    TimingReadError(bigip_timing_status code, const char *message) : std::runtime_error(message), code_(code) {}
    /** Return the BIGIP_TIMING_* status. */
    bigip_timing_status code() const noexcept { return code_; }

private:
    bigip_timing_status code_;
};

namespace detail {
inline std::string read_text(bigip_bytes raw) {
    return raw.length ? std::string(reinterpret_cast<const char *>(raw.data), raw.length) : std::string{};
}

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
 * Decode the original stats JSON without a connection.
 * @throws std::invalid_argument If the stats body or rule is invalid.
 * See @ref cpp_rule_timing_example for a complete program.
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

inline TimingSample ReadSession::sample_rule_timing(std::string_view rule) const {
    const auto path = detail::managed_string(rule);
    char *message = nullptr;
    bigip_timing_status status = BIGIP_TIMING_DRIVER_ERROR;
    const std::unique_ptr<const bigip_timing_sample, decltype(&bigip_timing_sample_free)> sample(
        bigip_session_sample_rule_timing(session_.get(), path.c_str(), &status, &message),
        bigip_timing_sample_free);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!sample) throw TimingReadError(status, error ? error.get() : "Cannot sample BIG-IP rule timing");
    bigip_timing_device device{};
    if (!bigip_timing_sample_device(sample.get(), &device)) throw std::logic_error("Missing timing device identity");
    return {{detail::read_text(device.member), detail::read_text(device.version), detail::read_text(device.build)},
        detail::own_rule_timing(bigip_timing_sample_rule(sample.get()))};
}

}
#endif
