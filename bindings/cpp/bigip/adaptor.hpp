// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_ADAPTOR_HPP
#define TCL_LSP_BIGIP_BINDING_ADAPTOR_HPP

#include "call.hpp"
#include "model.hpp"
#include "secret.hpp"
#include "transport.hpp"
#include "../../c/bigip/adaptor.h"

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
#include <vector>

/**
 * @file
 * Adaptor layer: reads of managed objects from an archive or a session, and the write of a secret
 * to one field.
 */

namespace bigip {

/** Format of an archive. */
enum class ArchiveFormat : std::uint32_t {
    scf = BIGIP_ARCHIVE_SCF, ucs = BIGIP_ARCHIVE_UCS, qkview = BIGIP_ARCHIVE_QKVIEW
};

namespace detail {
template <typename Reader>
const bigip_archive_read *read_projection(std::string_view name, std::initializer_list<std::string_view> fields,
                                          Reader read) {
    const auto path = managed_string(name);
    std::vector<std::string> keys;
    keys.reserve(fields.size());
    for (const auto field : fields) keys.push_back(managed_string(field));
    std::vector<const char *> arguments;
    arguments.reserve(keys.size());
    for (const auto &key : keys) arguments.push_back(key.c_str());
    const NativeCall call;
    char *message = nullptr;
    const auto *result = read(path.c_str(), arguments.data(), arguments.size(), &message);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!result) call.fail(std::runtime_error(error ? error.get() : "Cannot read BIG-IP object"));
    return result;
}
}

/**
 * Value of a managed field. It shares the storage of its read result, so it stays valid after the
 * result goes out of scope. A method for another type throws std::domain_error.
 */
class ArchiveValue {
public:
    /** Returns true if the driver confirmed that the field has no value. */
    bool is_null() const { return bigip_archive_value_kind(native()) == BIGIP_VALUE_NULL; }

    /** Returns the text. */
    std::string text() const {
        const auto *text = bigip_archive_value_text(native());
        if (!text) throw std::domain_error("archive value is not text");
        return text;
    }

    /** Returns the unsigned integer. */
    std::uint64_t number() const {
        std::uint64_t number{};
        if (!bigip_archive_value_unsigned(native(), &number)) {
            throw std::domain_error("archive value is not an unsigned integer");
        }
        return number;
    }

    /** Returns the size of a list or object. */
    std::size_t size() const {
        const auto kind = bigip_archive_value_kind(native());
        if (kind != BIGIP_VALUE_LIST && kind != BIGIP_VALUE_OBJECT) {
            throw std::domain_error("archive value is not a list or object");
        }
        return bigip_archive_value_size(native());
    }

    /** Returns the field names of an object, in lexical order. */
    std::vector<std::string> keys() const {
        if (bigip_archive_value_kind(native()) != BIGIP_VALUE_OBJECT) {
            throw std::domain_error("archive value is not an object");
        }
        const auto count = size();
        std::vector<std::string> result;
        result.reserve(count);
        for (std::size_t index = 0; index < count; ++index) {
            result.emplace_back(bigip_archive_value_field_name(native(), index));
        }
        return result;
    }

    /** Returns a field of an object. If there is no such field, it throws std::out_of_range. */
    ArchiveValue at(std::string_view key) const {
        const auto name = detail::managed_string(key);
        return child(bigip_archive_value_field(native(), name.c_str()));
    }

    /** Returns an item of a list. If there is no such item, it throws std::out_of_range. */
    ArchiveValue at(std::size_t index) const {
        return child(bigip_archive_value_at(native(), index));
    }

private:
    friend class ArchiveRead;
    std::shared_ptr<const bigip_archive_read> owner_;
    const bigip_archive_value *value_;

    ArchiveValue(std::shared_ptr<const bigip_archive_read> owner, const bigip_archive_value *value)
        : owner_(std::move(owner)), value_(value) {}

    const bigip_archive_value *native() const {
        return owner_ ? value_ : nullptr;
    }

    ArchiveValue child(const bigip_archive_value *value) const {
        if (!value) throw std::out_of_range("archive projection has no such value");
        return ArchiveValue(owner_, value);
    }
};

/** Result of one object read. It stays valid after the archive or session closes. */
class ArchiveRead {
public:
    /** Returns the state. Examine it before you use the value. */
    ReadState state() const { return static_cast<ReadState>(bigip_read_state(read_.get())); }

    /**
     * Returns an object value with the fields, or std::nullopt if the driver did not establish
     * them.
     */
    std::optional<ArchiveValue> value() const {
        const auto *value = bigip_archive_read_value(read_.get());
        if (!value) return std::nullopt;
        return ArchiveValue(read_, value);
    }

    /** Returns the revision, or std::nullopt if the state has none. */
    std::optional<std::string> revision() const {
        const auto *revision = bigip_archive_read_revision(read_.get());
        if (!revision) return std::nullopt;
        return std::string(revision);
    }

private:
    friend class Archive;
    friend class ReadSession;
    std::shared_ptr<const bigip_archive_read> read_;

    explicit ArchiveRead(const bigip_archive_read *read)
        : read_(read, bigip_archive_read_free) {}
};

/** Saved configuration that is ready for reads. See @ref cpp_archive_example. */
class Archive {
public:
    /** Opens a file. A failure throws std::runtime_error. */
    Archive(std::string_view path, ArchiveFormat format, std::optional<std::string_view> passphrase = std::nullopt) {
        const auto name = detail::managed_string(path);
        const auto password = passphrase ? detail::managed_string(*passphrase) : std::string{};
        char *message = nullptr;
        archive_.reset(bigip_archive_open(name.c_str(), static_cast<std::uint32_t>(format),
                                         passphrase ? password.c_str() : nullptr, &message));
        const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
        if (!archive_) throw std::runtime_error(error ? error.get() : "Cannot open BIG-IP archive");
    }

    /**
     * @anchor archive_read_cpp
     * Reads fields of an object. The kind is in catalogue form, such as "ltm/pool". The name must
     * be a full path.
     */
    ArchiveRead read(const std::string &kind, std::string_view name,
                     std::initializer_list<std::string_view> fields) const {
        return ArchiveRead(detail::read_projection(name, fields, [this, &kind](const auto *path,
            const auto *keys, auto count, char **error) {
            return bigip_archive_read_object(archive_.get(), kind.c_str(), path, keys, count, error);
        }));
    }

    /** @deprecated Write the kind as text, such as "ltm/pool". */
    [[deprecated("use the kind as text, such as \"ltm/pool\"")]]
    ArchiveRead read(ObjectKind kind, std::string_view name, std::initializer_list<std::string_view> fields) const {
        return read(std::string(detail::kind_text(kind)), name, fields);
    }

private:
    friend class EstateReader;
    std::unique_ptr<const bigip_archive, decltype(&bigip_archive_free)> archive_{nullptr, bigip_archive_free};
};

/** Result of one object read from an archive or a session. */
using ObjectRead = ArchiveRead;

inline ObjectRead ReadSession::read(const std::string &kind, std::string_view name,
                                    std::initializer_list<std::string_view> fields) const {
    return ObjectRead(detail::read_projection(name, fields, [this, &kind](const auto *path,
        const auto *keys, auto count, char **error) {
        return bigip_session_read_object(session_.get(), kind.c_str(), path, keys, count, error);
    }));
}

#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wdeprecated-declarations"
#endif
inline ObjectRead ReadSession::read(ObjectKind kind, std::string_view name,
                                    std::initializer_list<std::string_view> fields) const {
    return read(std::string(detail::kind_text(kind)), name, fields);
}
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic pop
#endif

inline SecretState Writer::write_secret(std::string_view component, std::string_view object,
                                        std::string_view field, const SecretToken &token) const {
    const auto type = detail::managed_string(component);
    const auto path = detail::managed_string(object);
    const auto name = detail::managed_string(field);
    const detail::NativeSecretToken native(token);
    const bigip_secret_field target{type.c_str(), path.c_str(), name.c_str()};
    return static_cast<SecretState>(detail::secret_request([&](auto *reason, char **error) {
        return bigip_write_secret(writer_.get(), &target, native.get(), reason, error);
    }));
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

}
#endif
