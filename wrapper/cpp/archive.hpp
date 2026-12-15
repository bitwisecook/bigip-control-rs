// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_ARCHIVE_HPP
#define TCL_LSP_BIGIP_ARCHIVE_HPP

#include "../c/bigip.h"

#include <cstdint>
#include <initializer_list>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace bigip {

/** Formats supported by the read-only snapshot driver. */
enum class ArchiveFormat : std::uint32_t {
    scf = BIGIP_ARCHIVE_SCF, ucs = BIGIP_ARCHIVE_UCS, qkview = BIGIP_ARCHIVE_QKVIEW
};

/** Managed configuration object kinds. */
enum class ObjectKind : std::uint32_t {
    virtual_server = BIGIP_OBJECT_VIRTUAL, pool = BIGIP_OBJECT_POOL, monitor = BIGIP_OBJECT_MONITOR,
    rule = BIGIP_OBJECT_RULE, dns_pool = BIGIP_OBJECT_DNS_POOL, wide_ip = BIGIP_OBJECT_WIDE_IP
};

namespace detail {
inline std::string managed_string(std::string_view value) {
    if (value.find('\0') != std::string_view::npos) {
        throw std::invalid_argument("BIG-IP argument contains a NUL byte");
    }
    return std::string(value);
}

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
    char *message = nullptr;
    const auto *result = read(path.c_str(), arguments.data(), arguments.size(), &message);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!result) throw std::runtime_error(error ? error.get() : "Cannot read BIG-IP object");
    return result;
}
}

/** A native projection value that retains its read result's storage. */
class ArchiveValue {
public:
    /** Return true for a confirmed null field. */
    bool is_null() const { return bigip_archive_value_kind(native()) == BIGIP_VALUE_NULL; }

    /** Return the string contents. An incompatible type throws std::domain_error. */
    std::string text() const {
        const auto *text = bigip_archive_value_text(native());
        if (!text) throw std::domain_error("archive value is not text");
        return text;
    }

    /** Return the unsigned integer. An incompatible type throws std::domain_error. */
    std::uint64_t number() const {
        std::uint64_t number{};
        if (!bigip_archive_value_unsigned(native(), &number)) {
            throw std::domain_error("archive value is not an unsigned integer");
        }
        return number;
    }

    /** Return a list or object's size. An incompatible type throws std::domain_error. */
    std::size_t size() const {
        const auto kind = bigip_archive_value_kind(native());
        if (kind != BIGIP_VALUE_LIST && kind != BIGIP_VALUE_OBJECT) {
            throw std::domain_error("archive value is not a list or object");
        }
        return bigip_archive_value_size(native());
    }

    /** Return an object's field names in lexical order. */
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

    /** Return a named field. A missing field throws std::out_of_range. */
    ArchiveValue at(std::string_view key) const {
        const auto name = detail::managed_string(key);
        return child(bigip_archive_value_field(native(), name.c_str()));
    }

    /** Return a list item. An invalid index throws std::out_of_range. */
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

/** Availability established by a managed read. */
enum class ReadState : std::uint32_t {
    invalid = BIGIP_READ_INVALID, unknown = BIGIP_READ_UNKNOWN, present = BIGIP_READ_PRESENT,
    absent = BIGIP_READ_ABSENT, versioned_absent = BIGIP_READ_VERSIONED_ABSENT
};

/** A managed projection with optional values and revision. */
class ArchiveRead {
public:
    /** Return the state established by the driver. */
    ReadState state() const { return static_cast<ReadState>(bigip_read_state(read_.get())); }

    /** Return the object value, or std::nullopt when the driver cannot establish it. */
    std::optional<ArchiveValue> value() const {
        const auto *value = bigip_archive_read_value(read_.get());
        if (!value) return std::nullopt;
        return ArchiveValue(read_, value);
    }

    /** Return the revision when the object is present or has versioned absence. */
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

/** An owning, read-only snapshot. See @ref cpp_archive_example. */
class Archive {
public:
    /** Index an archive once. A failed open throws std::runtime_error. */
    Archive(std::string_view path, ArchiveFormat format, std::optional<std::string_view> passphrase = std::nullopt) {
        const auto name = detail::managed_string(path);
        const auto password = passphrase ? detail::managed_string(*passphrase) : std::string{};
        char *message = nullptr;
        archive_.reset(bigip_archive_open(name.c_str(), static_cast<std::uint32_t>(format),
                                         passphrase ? password.c_str() : nullptr, &message));
        const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
        if (!archive_) throw std::runtime_error(error ? error.get() : "Cannot open BIG-IP archive");
    }

    /** Read managed fields of a qualified object. Results can outlive the archive. */
    ArchiveRead read(ObjectKind kind, std::string_view name, std::initializer_list<std::string_view> fields) const {
        return ArchiveRead(detail::read_projection(name, fields, [this, kind](const auto *path,
            const auto *keys, auto count, char **error) {
            return bigip_archive_read_object(archive_.get(), static_cast<std::uint32_t>(kind),
                                             path, keys, count, error);
        }));
    }

private:
    std::unique_ptr<const bigip_archive, decltype(&bigip_archive_free)> archive_{nullptr, bigip_archive_free};
};

/** SSH management connection settings. */
struct SshOptions {
    std::string_view host; /**< Management address or hostname. */
    std::string_view username; /**< SSH account. */
    std::string_view password; /**< SSH password. */
    std::string_view known_hosts; /**< Path to an OpenSSH known-hosts file. */
    std::uint16_t port = 22; /**< SSH port. Zero also selects 22. */
};

/** Owned managed read shared by archive and session drivers. */
using ObjectRead = ArchiveRead;

/** An owning read-only tmsh session. See @ref cpp_tmsh_example. */
class ReadSession {
public:
    /** Bind SSH settings. The connection opens when an object is read. */
    explicit ReadSession(const SshOptions &options) {
        const auto host = detail::managed_string(options.host);
        const auto username = detail::managed_string(options.username);
        const auto password = detail::managed_string(options.password);
        const auto known_hosts = detail::managed_string(options.known_hosts);
        const bigip_ssh_options native{host.c_str(), username.c_str(), password.c_str(), known_hosts.c_str(), options.port};
        char *message = nullptr;
        session_.reset(bigip_session_open_ssh(&native, &message));
        const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
        if (!session_) throw std::runtime_error(error ? error.get() : "Cannot bind BIG-IP SSH session");
    }

    /** Read managed fields of a qualified object. Results can outlive the session. */
    ObjectRead read(ObjectKind kind, std::string_view name, std::initializer_list<std::string_view> fields) const {
        return ObjectRead(detail::read_projection(name, fields, [this, kind](const auto *path,
            const auto *keys, auto count, char **error) {
            return bigip_session_read_object(session_.get(), static_cast<std::uint32_t>(kind),
                                             path, keys, count, error);
        }));
    }

private:
    std::unique_ptr<const bigip_session, decltype(&bigip_session_free)> session_{nullptr, bigip_session_free};
};

}
#endif
