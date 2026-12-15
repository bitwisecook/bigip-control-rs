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
    rule = BIGIP_OBJECT_RULE, dns_pool = BIGIP_OBJECT_DNS_POOL, wide_ip = BIGIP_OBJECT_WIDE_IP,
    dns_server_virtual = BIGIP_OBJECT_DNS_SERVER_VIRTUAL, profile = BIGIP_OBJECT_PROFILE,
    firewall_policy = BIGIP_OBJECT_FIREWALL_POLICY, waf_policy = BIGIP_OBJECT_WAF_POLICY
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

    /** @anchor archive_read_cpp Read managed fields of a qualified object. Results can outlive the archive. */
    ArchiveRead read(ObjectKind kind, std::string_view name, std::initializer_list<std::string_view> fields) const {
        return ArchiveRead(detail::read_projection(name, fields, [this, kind](const auto *path,
            const auto *keys, auto count, char **error) {
            return bigip_archive_read_object(archive_.get(), static_cast<std::uint32_t>(kind),
                                             path, keys, count, error);
        }));
    }

private:
    friend class EstateReader;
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

/** HTTPS connection settings. */
struct RestOptions {
    std::string_view host; /**< Management address or hostname. */
    std::string_view username; /**< HTTPS account. */
    std::string_view password; /**< HTTPS password. */
    std::uint16_t port = 443; /**< HTTPS port. Zero also selects 443. */
    bool insecure = false; /**< Explicitly disable certificate verification. */
};

/** HTTP methods available for inspecting catalogue routes. */
enum class RestMethod : std::uint32_t {
    get = BIGIP_REST_GET, head = BIGIP_REST_HEAD, options = BIGIP_REST_OPTIONS
};

/** Native status, header entries and bytes retained after the session closes. */
class RestResponse {
public:
    /** Return the HTTP status code. */
    std::uint16_t status() const { return bigip_rest_response_status(response_.get()); }

    /** Return the body in a byte vector. */
    std::vector<std::uint8_t> body() const {
        const auto bytes = bigip_rest_response_body(response_.get());
        if (!bytes.length) return {};
        return {bytes.data, bytes.data + bytes.length};
    }

    /** Return every header entry, including repeats. */
    std::vector<std::pair<std::string, std::string>> headers() const {
        std::vector<std::pair<std::string, std::string>> entries;
        const auto count = bigip_rest_response_header_count(response_.get());
        entries.reserve(count);
        for (std::size_t i = 0; i < count; ++i) {
            bigip_rest_header header{};
            if (bigip_rest_response_header(response_.get(), i, &header)) {
                entries.emplace_back(text(header.name), text(header.value));
            }
        }
        return entries;
    }

private:
    friend class ReadSession;
    std::unique_ptr<const bigip_rest_response, decltype(&bigip_rest_response_free)> response_;

    explicit RestResponse(const bigip_rest_response *response) : response_(response, bigip_rest_response_free) {}

    static std::string text(bigip_bytes bytes) {
        return bytes.length ? std::string(reinterpret_cast<const char *>(bytes.data), bytes.length) : std::string{};
    }
};

namespace detail {
template <typename Parameters, typename Query, typename Use>
auto with_rest_request(std::string_view route,
    const Parameters& parameters, const Query& query,
    std::uint32_t method, Use use) {
    const auto path = detail::managed_string(route);
    std::vector<std::string> arguments;
    for (const auto& param : parameters) arguments.push_back(detail::managed_string(param));
    std::vector<const char *> pointers;
    for (const auto &argument : arguments) pointers.push_back(argument.c_str());
    std::vector<std::pair<std::string, std::string>> pairs;
    for (const auto &[name, value] : query) pairs.emplace_back(detail::managed_string(name), detail::managed_string(value));
    std::vector<bigip_rest_query> request_query;
    for (const auto &[name, value] : pairs) request_query.push_back({name.c_str(), value.c_str()});
    const bigip_rest_request request{path.c_str(), pointers.data(), pointers.size(),
        request_query.data(), request_query.size(), method};
    return use(request);
}

template <typename Parameters>
std::string bind_rest_target(std::string_view route, const Parameters& parameters,
    std::initializer_list<std::pair<std::string_view, std::string_view>> query) {
    return with_rest_request(route, parameters, query, 0,
        [](const bigip_rest_request &request) {
            char *message = nullptr;
            const std::unique_ptr<char, decltype(&bigip_parse_error_free)> target(
                bigip_rest_request_target(&request, &message), bigip_parse_error_free);
            const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
            if (!target) throw std::invalid_argument(error ? error.get() : "Cannot bind BIG-IP REST route");
            return std::string(target.get());
        });
}
}

/** Bind an encoded v21 REST request target without a session. See @ref cpp_rest_target_example. */
inline std::string rest_request_target(std::string_view route,
    std::initializer_list<std::string_view> parameters = {},
    std::initializer_list<std::pair<std::string_view, std::string_view>> query = {}) {
    return detail::bind_rest_target(route, parameters, query);
}

/** Bind a v21 template using parameters assembled at runtime. See @ref cpp_rest_target_example. */
template <typename Parameter>
std::string rest_request_target(std::string_view route,
    const std::vector<Parameter>& parameters,
    std::initializer_list<std::pair<std::string_view, std::string_view>> query = {}) {
    return detail::bind_rest_target(route, parameters, query);
}

struct TimingSample;
struct ConnectionSample;
struct PoolMembers;
struct MonitorRead;
struct VirtualRead;

/** An owning read-only session. See @ref cpp_tmsh_example and @ref cpp_rest_example. */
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

    /** Open an HTTPS session and establish the device identity. */
    explicit ReadSession(const RestOptions &options) : ReadSession(options, false) {}

    /** @anchor tmsh_over_https_cpp Open a read-only tmsh session over HTTPS. See @ref cpp_tmsh_example. */
    static ReadSession tmsh_over_rest(const RestOptions &options) { return ReadSession(options, true); }

    /** Sample timing and verify the appliance identity. See @ref cpp_sample_timing_example. */
    TimingSample sample_rule_timing(std::string_view rule) const;

    /** Sample both legs of connections through native REST. See @ref cpp_sample_connections_example. */
    ConnectionSample sample_connections(std::uint16_t listener_port) const;

    /** Read the configured pool members. See @ref cpp_pool_members_example. */
    PoolMembers pool_members(std::string_view pool) const;

    /** Read pool members and monitor policy together. See @ref cpp_pool_members_example. */
    PoolMembers pool_configuration(std::string_view pool) const;

    /** @anchor virtual_configuration_cpp Read the listener and linked configuration. See @ref cpp_virtual_configuration_example. */
    VirtualRead virtual_configuration(std::string_view name) const;

    /** Read interval and timeout together. See @ref cpp_monitor_timing_example. */
    MonitorRead monitor_timing(std::string_view monitor) const;

    /** Inspect a v21 route with unescaped template parameters and query pairs. */
    RestResponse inspect(RestMethod method, std::string_view route,
        std::initializer_list<std::string_view> parameters = {},
        std::initializer_list<std::pair<std::string_view, std::string_view>> query = {}) const {
        return inspect_parameters(method, route, parameters, query);
    }

    /** @anchor inspect_rest_cpp Inspect a v21 route with parameters and query pairs assembled at runtime. */
    template <typename Parameter, typename Query = std::initializer_list<std::pair<std::string_view, std::string_view>>>
    RestResponse inspect(RestMethod method, std::string_view route, const std::vector<Parameter>& parameters,
        const Query& query = {}) const {
        return inspect_parameters(method, route, parameters, query);
    }

    /** @anchor tmsh_read_cpp Read managed fields of a qualified object. Results can outlive the session. */
    ObjectRead read(ObjectKind kind, std::string_view name, std::initializer_list<std::string_view> fields) const {
        return ObjectRead(detail::read_projection(name, fields, [this, kind](const auto *path,
            const auto *keys, auto count, char **error) {
            return bigip_session_read_object(session_.get(), static_cast<std::uint32_t>(kind),
                                             path, keys, count, error);
        }));
    }

private:
    friend class EstateReader;
    ReadSession(const RestOptions &options, bool tmsh) {
        const auto host = detail::managed_string(options.host);
        const auto username = detail::managed_string(options.username);
        const auto password = detail::managed_string(options.password);
        const bigip_rest_options native{host.c_str(), username.c_str(), password.c_str(), options.port, options.insecure};
        char *message = nullptr;
        session_.reset(tmsh ? bigip_session_open_tmsh_rest(&native, &message)
                            : bigip_session_open_rest(&native, &message));
        const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
        if (!session_) throw std::runtime_error(error ? error.get() : "Cannot open BIG-IP REST session");
    }

    template <typename Parameters, typename Query>
    RestResponse inspect_parameters(RestMethod method, std::string_view route, const Parameters& parameters,
        const Query& query) const {
        return detail::with_rest_request(route, parameters, query, static_cast<std::uint32_t>(method),
            [this](const bigip_rest_request &request) {
                char *message = nullptr;
                const auto *response = bigip_session_inspect_rest(session_.get(), &request, &message);
                const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
                if (!response) throw std::runtime_error(error ? error.get() : "Cannot inspect BIG-IP REST route");
                return RestResponse(response);
            });
    }

    std::unique_ptr<const bigip_session, decltype(&bigip_session_free)> session_{nullptr, bigip_session_free};
};

}
#endif
