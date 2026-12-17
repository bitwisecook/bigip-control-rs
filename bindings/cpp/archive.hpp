// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_ARCHIVE_HPP
#define TCL_LSP_BIGIP_ARCHIVE_HPP

#include "../c/bigip.h"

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

namespace bigip {

/** Format of an archive. */
enum class ArchiveFormat : std::uint32_t {
    scf = BIGIP_ARCHIVE_SCF, ucs = BIGIP_ARCHIVE_UCS, qkview = BIGIP_ARCHIVE_QKVIEW
};

/**
 * Kind of a managed object. A read accepts the first six kinds. The other kinds occur only in an
 * estate.
 */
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

// An exception cannot go through the C library. The library calls a driver and a resolver in the
// thread of the request, so the request gets the exception from here.
inline std::exception_ptr &callback_exception() noexcept {
    thread_local std::exception_ptr exception;
    return exception;
}

/** One call of the C library. It adds the exception of a driver to the error of the call. */
class NativeCall {
public:
    NativeCall() noexcept { callback_exception() = nullptr; }
    NativeCall(const NativeCall &) = delete;
    NativeCall &operator=(const NativeCall &) = delete;

    template <typename Error>
    [[noreturn]] void fail(const Error &error) const {
        const auto cause = std::exchange(callback_exception(), nullptr);
        if (!cause) throw error;
        try {
            std::rethrow_exception(cause);
        } catch (...) {
            std::throw_with_nested(error);
        }
    }
};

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

/**
 * State of an observation. Versioned absence is absence with a revision from the authority. No
 * driver reports absence: if it does not find an object, the state is unknown or the read fails.
 */
enum class ReadState : std::uint32_t {
    invalid = BIGIP_READ_INVALID, unknown = BIGIP_READ_UNKNOWN, present = BIGIP_READ_PRESENT,
    absent = BIGIP_READ_ABSENT, versioned_absent = BIGIP_READ_VERSIONED_ABSENT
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
     * Reads fields of an object. The name must be a full path.
     */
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

/** Connection settings for SSH. */
struct SshOptions {
    std::string_view host; /**< Management address or DNS name. */
    std::string_view username; /**< SSH account. */
    std::string_view password; /**< SSH password. */
    std::string_view known_hosts; /**< Path of an OpenSSH known-hosts file. It must contain the host key. */
    std::uint16_t port = 22; /**< Zero selects 22. */
};

/** Result of one object read from an archive or a session. */
using ObjectRead = ArchiveRead;

/** Connection settings for HTTPS. */
struct RestOptions {
    std::string_view host; /**< Management address or DNS name. */
    std::string_view username; /**< BIG-IP account. */
    std::string_view password; /**< Account password. */
    std::uint16_t port = 443; /**< Zero selects 443. */
    bool insecure = false; /**< True disables the validation of the server certificate. */
};

/** HTTP method for a route. Only methods that read are available. */
enum class RestMethod : std::uint32_t {
    get = BIGIP_REST_GET, head = BIGIP_REST_HEAD, options = BIGIP_REST_OPTIONS
};

/** HTTP reply from a device. It stays valid after the session closes. */
class RestResponse {
public:
    /** Returns the HTTP status. An error status is also a response. */
    std::uint16_t status() const { return bigip_rest_response_status(response_.get()); }

    /** Returns the original bytes of the body. */
    std::vector<std::uint8_t> body() const {
        const auto bytes = bigip_rest_response_body(response_.get());
        if (!bytes.length) return {};
        return {bytes.data, bytes.data + bytes.length};
    }

    /** Returns the headers. A name can occur more than once. */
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

/**
 * iControl REST request for RestDriver::send(). The views are valid only during the call. The body can
 * contain the value of a secret, so do not write it to a log.
 */
struct RestMessage {
    std::string_view method; /**< HTTP method, such as `GET`. */
    std::string_view target; /**< Path and query, without the host. */
    std::vector<std::pair<std::string_view, std::string_view>> headers; /**< Headers. They have no credentials. */
    std::string_view body; /**< Body. It is empty for a read. */
};

/** Answer of a device that RestDriver::send() returns. */
struct RestAnswer {
    std::uint16_t status; /**< HTTP status, from 100 to 999. */
    std::vector<std::pair<std::string, std::string>> headers = {}; /**< Headers. A name can occur more than once. */
    std::string body = {}; /**< Original bytes of the body. */
};

/**
 * iControl REST driver that you write with your own HTTP client. Make a subclass, and give it to a
 * ReadSession or a Writer. The library makes each request, and decodes and checks each answer. If more
 * than one thread uses the driver, it must permit this. See @ref cpp_driver_example.
 */
class RestDriver {
public:
    virtual ~RestDriver() = default;
    /**
     * Sends one request one time, and returns the answer with any status. Add the credentials and a
     * time limit, and do not follow a redirect.
     *
     * If this throws an exception, the library reports that the result is not known. Use
     * std::rethrow_if_nested() to get the exception from the error of the session or the writer.
     */
    virtual RestAnswer send(const RestMessage &request) = 0;
    /**
     * True if send() verifies the certificate of the appliance. The library sends a request with a
     * secret only through a driver that does, because another host could read it. The library reads
     * this when it makes the driver.
     */
    virtual bool verifies_tls() const { return false; }
};

namespace detail {
using RestDriverHandle = std::unique_ptr<const bigip_rest_driver, decltype(&bigip_rest_driver_free)>;

inline std::string_view view(bigip_bytes bytes) {
    return bytes.length ? std::string_view(reinterpret_cast<const char *>(bytes.data), bytes.length) : std::string_view{};
}

inline bool call_driver(void *context, const bigip_rest_message *native, bigip_rest_answer *output) noexcept {
    try {
        RestMessage request{native->method, native->target, {}, view(native->body)};
        for (std::size_t i = 0; i < native->header_count; ++i) {
            request.headers.emplace_back(view(native->headers[i].name), view(native->headers[i].value));
        }
        const auto answer = (*static_cast<const std::shared_ptr<RestDriver> *>(context))->send(request);
        bool valid = bigip_rest_answer_set_status(output, answer.status) &&
                     bigip_rest_answer_add_body(output, answer.body.data(), answer.body.size());
        for (const auto &[name, value] : answer.headers) {
            valid = valid && bigip_rest_answer_add_header(output, name.c_str(), value.c_str());
        }
        if (!valid) throw std::invalid_argument("The answer of the driver has an invalid status or header");
        return true;
    } catch (...) {
        callback_exception() = std::current_exception();
        return false;
    }
}

inline void free_driver(void *context) noexcept { delete static_cast<std::shared_ptr<RestDriver> *>(context); }

inline RestDriverHandle make_driver(const std::shared_ptr<RestDriver> &driver) {
    if (!driver) throw std::invalid_argument("The REST driver is null");
    auto context = std::make_unique<std::shared_ptr<RestDriver>>(driver);
    RestDriverHandle handle(bigip_rest_driver_new(call_driver, context.get(), free_driver, nullptr), bigip_rest_driver_free);
    if (!handle) throw std::runtime_error("Cannot make the REST driver");
    static_cast<void>(context.release()); // the library frees it
    bigip_rest_driver_set_verifies_tls(handle.get(), driver->verifies_tls());
    return handle;
}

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

/**
 * Returns the encoded path and query of a v21 route. It does not connect to a device. A route that
 * is not valid throws std::invalid_argument. See @ref cpp_rest_target_example.
 */
inline std::string rest_request_target(std::string_view route,
    std::initializer_list<std::string_view> parameters = {},
    std::initializer_list<std::pair<std::string_view, std::string_view>> query = {}) {
    return detail::bind_rest_target(route, parameters, query);
}

/**
 * Returns the encoded path and query of a v21 route, with parameters from a vector. See
 * @ref cpp_rest_target_example.
 */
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
struct DeclaredApplications;
struct DeclaredApplicationRead;
struct DeclaredCheck;
class DeclaredPlan;
class TmshQuery;
struct TmshOutput;

/** Read-only connection to a device. See @ref cpp_tmsh_example and @ref cpp_rest_example. */
class ReadSession {
public:
    /** Makes a tmsh session over SSH. The connection opens at the first read. */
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

    /** Opens an iControl REST session and reads the identity of the device. */
    explicit ReadSession(const RestOptions &options) : ReadSession(options, false) {}

    /**
     * @anchor read_session_driver_cpp
     * Opens a session that uses your driver, and reads the identity of the device. The session shares
     * the driver. If send() throws an exception, it is nested in the error. See @ref cpp_driver_example.
     */
    explicit ReadSession(const std::shared_ptr<RestDriver> &driver) {
        const auto native = detail::make_driver(driver);
        const detail::NativeCall call;
        char *message = nullptr;
        session_.reset(bigip_session_open_driver(native.get(), &message));
        const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
        if (!session_) call.fail(std::runtime_error(error ? error.get() : "Cannot open BIG-IP REST session"));
    }

    /**
     * @anchor tmsh_over_https_cpp
     * Opens a session that runs tmsh through iControl REST. See @ref cpp_tmsh_example.
     */
    static ReadSession tmsh_over_rest(const RestOptions &options) { return ReadSession(options, true); }

    /**
     * Reads any tmsh component: its configuration, its state or its manual page. A failure throws
     * std::runtime_error. See @ref cpp_tmsh_change_example.
     */
    TmshOutput tmsh(const TmshQuery &query) const;

    /**
     * Reads the timing counters of an iRule through iControl REST. If the device changes during the
     * read, it throws TimingReadError. See @ref cpp_sample_timing_example.
     */
    TimingSample sample_rule_timing(std::string_view rule) const;

    /**
     * Reads the connections to a listener port through iControl REST. If the device changes during
     * the read, it throws ConnectionReadError. See @ref cpp_sample_connections_example.
     */
    ConnectionSample sample_connections(std::uint16_t listener_port) const;

    /**
     * Reads the path of each application of the Declarative API through iControl REST. If the read
     * fails, it throws DeclaredError. See @ref cpp_declared_example.
     */
    DeclaredApplications declared_applications() const;

    /**
     * Reads an application as it is now. If the read fails, it throws DeclaredError. See
     * @ref cpp_declared_example.
     */
    DeclaredApplicationRead declared_application(std::string_view application) const;

    /**
     * Finds what prevents a plan on this device. It changes nothing. If a read fails, it throws
     * DeclaredError. See @ref cpp_declared_example.
     */
    DeclaredCheck check_declared(const DeclaredPlan &plan) const;

    /** Reads the configured members of an LTM pool. See @ref cpp_pool_members_example. */
    PoolMembers pool_members(std::string_view pool) const;

    /**
     * Reads the members and the monitor policy of a pool together. If the pool changes during the
     * read, the state is unknown. See @ref cpp_pool_members_example.
     */
    PoolMembers pool_configuration(std::string_view pool) const;

    /**
     * @anchor virtual_configuration_cpp
     * Reads the listener, the default pool and the iRules with one revision. See
     * @ref cpp_virtual_configuration_example.
     */
    VirtualRead virtual_configuration(std::string_view name) const;

    /**
     * Reads the interval and the timeout of a monitor with one revision. The REST and tmsh drivers
     * read TCP monitors only. See @ref cpp_monitor_timing_example.
     */
    MonitorRead monitor_timing(std::string_view monitor) const;

    /**
     * Sends a read-only request to a v21 route. The parameters replace the template segments, in
     * order. Parameters and query values have no URL encoding.
     */
    RestResponse inspect(RestMethod method, std::string_view route,
        std::initializer_list<std::string_view> parameters = {},
        std::initializer_list<std::pair<std::string_view, std::string_view>> query = {}) const {
        return inspect_parameters(method, route, parameters, query);
    }

    /**
     * @anchor inspect_rest_cpp
     * Sends a read-only request to a v21 route, with parameters from a vector.
     */
    template <typename Parameter, typename Query = std::initializer_list<std::pair<std::string_view, std::string_view>>>
    RestResponse inspect(RestMethod method, std::string_view route, const std::vector<Parameter>& parameters,
        const Query& query = {}) const {
        return inspect_parameters(method, route, parameters, query);
    }

    /**
     * @anchor tmsh_read_cpp
     * Reads fields of an object. The name must be a full path.
     */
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
                const detail::NativeCall call;
                char *message = nullptr;
                const auto *response = bigip_session_inspect_rest(session_.get(), &request, &message);
                const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
                if (!response) call.fail(std::runtime_error(error ? error.get() : "Cannot inspect BIG-IP REST route"));
                return RestResponse(response);
            });
    }

    std::unique_ptr<const bigip_session, decltype(&bigip_session_free)> session_{nullptr, bigip_session_free};
};

}
#endif
