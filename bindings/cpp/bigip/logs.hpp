// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_LOGS_HPP
#define TCL_LSP_BIGIP_BINDING_LOGS_HPP

#include "control.hpp"
#include "../../c/bigip/logs.h"

#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace bigip {

/** The native file selected by the host. */
enum class LogSource : std::uint32_t { audit = BIGIP_LOG_AUDIT, ltm = BIGIP_LOG_LTM };

/** The verified member and source that supplied the log bytes. */
struct LogOrigin {
    LogSource source;
    std::string authority;
    DeviceIdentity device;
};

/** A configuration, monitor, session, or continuity signal. */
enum class LogKind : std::uint32_t {
    created = BIGIP_LOG_CREATED,
    modified = BIGIP_LOG_MODIFIED,
    deleted = BIGIP_LOG_DELETED,
    renamed = BIGIP_LOG_RENAMED,
    monitor_up = BIGIP_LOG_MONITOR_UP,
    monitor_down = BIGIP_LOG_MONITOR_DOWN,
    monitor_checking = BIGIP_LOG_MONITOR_CHECKING,
    monitor_unknown = BIGIP_LOG_MONITOR_UNKNOWN,
    session_enabled = BIGIP_LOG_SESSION_ENABLED,
    session_disabled = BIGIP_LOG_SESSION_DISABLED,
    session_unknown = BIGIP_LOG_SESSION_UNKNOWN,
    interrupted = BIGIP_LOG_INTERRUPTED,
    oversize_frame = BIGIP_LOG_OVERSIZE_FRAME,
};

/** An owned hint or gap. */
struct LogEvidence {
    LogKind kind;
    std::optional<std::string> code;
    std::optional<std::string> pool;
    std::optional<std::string> member;
};

/** The evidence received from one provisioned source at a host timestamp. */
struct LogBatch {
    LogOrigin origin;
    std::uint64_t received_at_ms;
    std::vector<LogEvidence> evidence;
};

/** A move-only native reader for one newline-framed log. */
class LogReader {
public:
    /** Copies the supplied origin. Serialize calls on each reader. */
    explicit LogReader(const LogOrigin &origin) {
        detail::check_abi();
        const auto authority = detail::c_text(origin.authority);
        const auto member = detail::c_text(origin.device.member);
        const auto version = detail::c_text(origin.device.version);
        const auto build = detail::c_text(origin.device.build);
        const bigip_log_origin input{static_cast<std::uint32_t>(origin.source),
            authority.c_str(), member.c_str(), version.c_str(), build.c_str()};
        bigip_log_reader *raw = nullptr;
        detail::control_call([&](auto **error) { return bigip_log_reader_new(&input, &raw, error); });
        reader_.reset(raw);
    }

    /** Supplies a chunk of at most 16 KiB. Receipt time is in Unix milliseconds. */
    LogBatch push(std::string_view bytes, std::uint64_t received_at_ms) {
        bigip_log_batch *raw = nullptr;
        detail::control_call([&](auto **error) {
            return bigip_log_reader_push(reader_.get(),
                reinterpret_cast<const std::uint8_t *>(bytes.data()), bytes.size(),
                received_at_ms, &raw, error);
        });
        return copy(raw);
    }

    /** Discards an incomplete record and returns the interruption gap. */
    LogBatch interrupted(std::uint64_t received_at_ms) {
        bigip_log_batch *raw = nullptr;
        detail::control_call([&](auto **error) {
            return bigip_log_reader_interrupted(reader_.get(), received_at_ms, &raw, error);
        });
        return copy(raw);
    }

private:
    detail::Owned<bigip_log_reader, bigip_log_reader_free> reader_;

    static std::optional<std::string> optional_text(const char *text) {
        if (!text) return std::nullopt;
        return std::string(text);
    }

    static LogBatch copy(bigip_log_batch *raw) {
        const detail::Owned<bigip_log_batch, bigip_log_batch_free> owned(raw);
        bigip_log_origin origin{};
        if (!bigip_log_batch_origin(raw, &origin))
            throw std::logic_error("The native log batch is missing its origin");
        LogBatch result{{static_cast<LogSource>(origin.source), origin.authority,
            {origin.member, origin.version, origin.build}}, bigip_log_batch_received_at_ms(raw), {}};
        const auto count = bigip_log_batch_count(raw);
        result.evidence.reserve(count);
        for (std::size_t index = 0; index < count; ++index) {
            bigip_log_evidence row{};
            if (!bigip_log_batch_at(raw, index, &row))
                throw std::logic_error("The native log batch is missing a row");
            result.evidence.push_back({static_cast<LogKind>(row.kind),
                optional_text(row.code), optional_text(row.pool), optional_text(row.member)});
        }
        return result;
    }
};

}

#endif
