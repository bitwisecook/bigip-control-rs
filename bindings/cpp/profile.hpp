// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_PROFILE_HPP
#define TCL_LSP_BIGIP_PROFILE_HPP

#include "archive.hpp"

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

/** Identity of a device and its software. */
struct DeviceIdentity {
    std::string member; /**< Identity of the device. A manifest uses the same text for the writer. */
    std::string version; /**< Software version. */
    std::string build; /**< Software build. */
};

/** Identity of the device of a timing sample. */
using TimingDevice = DeviceIdentity;

/** Timing counters and the device that they came from. */
struct TimingSample {
    TimingDevice device; /**< Device that the counters came from. */
    RuleTiming timing; /**< Counters of the iRule. */
};

/** Failed timing read. */
class TimingReadError : public std::runtime_error {
public:
    /// Makes an error from a BIGIP_TIMING_* status and a message.
    TimingReadError(bigip_timing_status code, const char *message) : std::runtime_error(message), code_(code) {}
    /** Returns the BIGIP_TIMING_* status. */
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

inline TimingSample ReadSession::sample_rule_timing(std::string_view rule) const {
    const detail::NativeCall call;
    const auto path = detail::managed_string(rule);
    char *message = nullptr;
    bigip_timing_status status = BIGIP_TIMING_DRIVER_ERROR;
    const std::unique_ptr<const bigip_timing_sample, decltype(&bigip_timing_sample_free)> sample(
        bigip_session_sample_rule_timing(session_.get(), path.c_str(), &status, &message),
        bigip_timing_sample_free);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!sample) call.fail(TimingReadError(status, error ? error.get() : "Cannot sample BIG-IP rule timing"));
    bigip_timing_device device{};
    if (!bigip_timing_sample_device(sample.get(), &device)) throw std::logic_error("Missing timing device identity");
    return {{detail::read_text(device.member), detail::read_text(device.version), detail::read_text(device.build)},
        detail::own_rule_timing(bigip_timing_sample_rule(sample.get()))};
}

}
#endif
