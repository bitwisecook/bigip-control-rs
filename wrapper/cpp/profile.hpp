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

/** Owning counters from a saved rule stats response. */
struct RuleTiming {
    std::string path; /**< Qualified rule path. */
    std::optional<std::uint64_t> generation; /**< Optional configuration generation. */
    std::vector<EventTiming> events; /**< Event and priority rows. */
};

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

    const auto counter = [](bigip_optional_counter raw) -> std::optional<std::uint64_t> {
        return raw.present ? std::optional{raw.value} : std::nullopt;
    };
    const auto name = [](bigip_bytes raw) {
        return raw.length ? std::string(reinterpret_cast<const char *>(raw.data), raw.length) : std::string{};
    };
    RuleTiming result{name(bigip_rule_timing_path(native.get())), counter(bigip_rule_timing_generation(native.get())), {}};
    const auto count = bigip_rule_timing_event_count(native.get());
    result.events.reserve(count);
    for (std::size_t index = 0; index < count; ++index) {
        bigip_timing_event row{};
        if (!bigip_rule_timing_event(native.get(), index, &row)) {
            throw std::logic_error("Invalid BIG-IP timing row index");
        }
        result.events.push_back({name(row.event), counter(row.priority), counter(row.executions),
            counter(row.failures), counter(row.aborts), counter(row.min_cycles),
            counter(row.avg_cycles), counter(row.max_cycles)});
    }
    return result;
}

}
#endif
