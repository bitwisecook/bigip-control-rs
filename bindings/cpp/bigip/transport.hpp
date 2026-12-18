// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_TRANSPORT_HPP
#define TCL_LSP_BIGIP_BINDING_TRANSPORT_HPP

#include "call.hpp"
#include "secret.hpp"
#include "../../c/bigip/transport.h"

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
 * Transport layer: the connection settings, ReadSession and Writer, and the iControl REST driver
 * that you write with your own HTTP client.
 */

namespace bigip {

/** Connection settings for SSH. */
struct SshOptions {
    std::string_view host; /**< Management address or DNS name. */
    std::string_view username; /**< SSH account. */
    std::string_view password; /**< SSH password. */
    std::string_view known_hosts; /**< Path of an OpenSSH known-hosts file. It must contain the host key. */
    std::uint16_t port = 22; /**< Zero selects 22. */
};

/** Connection settings for HTTPS. */
struct RestOptions {
    std::string_view host; /**< Management address or DNS name. */
    std::string_view username; /**< BIG-IP account. */
    std::string_view password; /**< Account password. */
    std::uint16_t port = 443; /**< Zero selects 443. */
    bool insecure = false; /**< True disables the validation of the server certificate. */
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

/**
 * The request of the C library that a driver answers now, on this thread. A test device in this
 * process, such as FixtureDevice, answers it in place, and sets `answered`.
 */
struct NativeExchange {
    const bigip_rest_message *request;
    bigip_rest_answer *answer;
    bool answered;
};

inline NativeExchange *&native_exchange() noexcept {
    thread_local NativeExchange *exchange = nullptr;
    return exchange;
}

/** Makes an exchange current for the time of one call of a driver. */
class CurrentExchange {
public:
    CurrentExchange(const bigip_rest_message *request, bigip_rest_answer *answer) noexcept
        : exchange_{request, answer, false}, previous_(std::exchange(native_exchange(), &exchange_)) {}
    CurrentExchange(const CurrentExchange &) = delete;
    CurrentExchange &operator=(const CurrentExchange &) = delete;
    ~CurrentExchange() { native_exchange() = previous_; }
    bool answered() const noexcept { return exchange_.answered; }

private:
    NativeExchange exchange_;
    NativeExchange *previous_;
};

inline bool call_driver(void *context, const bigip_rest_message *native, bigip_rest_answer *output) noexcept {
    try {
        RestMessage request{native->method, native->target, {}, view(native->body)};
        for (std::size_t i = 0; i < native->header_count; ++i) {
            request.headers.emplace_back(view(native->headers[i].name), view(native->headers[i].value));
        }
        const CurrentExchange exchange(native, output);
        const auto answer = (*static_cast<const std::shared_ptr<RestDriver> *>(context))->send(request);
        if (exchange.answered()) return true;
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
class RestResponse;
class ArchiveRead;
enum class [[deprecated("use the kind as text, such as \"ltm/pool\"")]] ObjectKind : std::uint32_t;
enum class RestMethod : std::uint32_t;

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

    /**
     * Reads the configured members of an LTM pool. See @ref cpp_pool_members_example.
     * @deprecated Use Adaptor::open(), Adaptor::device() and Device::load(). This name goes in the next minor version.
     */
    [[deprecated("use bigip::Adaptor::open, Adaptor::device and Device::load")]]
    PoolMembers pool_members(std::string_view pool) const;

    /**
     * Reads the members and the monitor policy of a pool together. If the pool changes during the
     * read, the state is unknown. See @ref cpp_pool_members_example.
     * @deprecated Use Adaptor::open(), Adaptor::device() and Device::load(). This name goes in the next minor version.
     */
    [[deprecated("use bigip::Adaptor::open, Adaptor::device and Device::load")]]
    PoolMembers pool_configuration(std::string_view pool) const;

    /**
     * @anchor virtual_configuration_cpp
     * Reads the listener, the default pool and the iRules with one revision. See
     * @ref cpp_virtual_configuration_example.
     * @deprecated Use Adaptor::open(), Adaptor::device() and Device::load(). This name goes in the next minor version.
     */
    [[deprecated("use bigip::Adaptor::open, Adaptor::device and Device::load")]]
    VirtualRead virtual_configuration(std::string_view name) const;

    /**
     * Reads the interval and the timeout of a monitor with one revision. The REST and tmsh drivers
     * read TCP monitors only. See @ref cpp_monitor_timing_example.
     * @deprecated Use Adaptor::open(), Adaptor::device() and Device::load(). This name goes in the next minor version.
     */
    [[deprecated("use bigip::Adaptor::open, Adaptor::device and Device::load")]]
    MonitorRead monitor_timing(std::string_view monitor) const;

    /**
     * Sends a read-only request to a v21 route. The parameters replace the template segments, in
     * order. Parameters and query values have no URL encoding.
     */
    RestResponse inspect(RestMethod method, std::string_view route,
        std::initializer_list<std::string_view> parameters = {},
        std::initializer_list<std::pair<std::string_view, std::string_view>> query = {}) const;

    /**
     * @anchor inspect_rest_cpp
     * Sends a read-only request to a v21 route, with parameters from a vector.
     */
    template <typename Parameter, typename Query = std::initializer_list<std::pair<std::string_view, std::string_view>>>
    RestResponse inspect(RestMethod method, std::string_view route, const std::vector<Parameter>& parameters,
        const Query& query = {}) const;

    /**
     * @anchor tmsh_read_cpp
     * Reads fields of an object. The kind is in catalogue form, such as "ltm/pool". The name must
     * be a full path.
     */
    ArchiveRead read(const std::string &kind, std::string_view name,
                     std::initializer_list<std::string_view> fields) const;

    /** @deprecated Write the kind as text, such as "ltm/pool". */
    [[deprecated("use the kind as text, such as \"ltm/pool\"")]]
    ArchiveRead read(ObjectKind kind, std::string_view name, std::initializer_list<std::string_view> fields) const;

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
        const Query& query) const;

    std::unique_ptr<const bigip_session, decltype(&bigip_session_free)> session_{nullptr, bigip_session_free};
};

/**
 * Connection that can change a device. A ReadSession can only read. Only the writer has the secret
 * resolver. See @ref cpp_write_secret_example.
 */
class Writer {
public:
    /**
     * Opens an iControl REST connection, and reads the identity of the device. The value of a secret
     * goes to the device in the body of an HTTPS request, so use `insecure` only for a test.
     * @throws std::runtime_error If the connection fails.
     */
    explicit Writer(const RestOptions &options, const std::optional<SecretSource> &secrets = std::nullopt) {
        const auto host = detail::managed_string(options.host);
        const auto username = detail::managed_string(options.username);
        const auto password = detail::managed_string(options.password);
        const bigip_rest_options native{host.c_str(), username.c_str(), password.c_str(), options.port, options.insecure};
        open([&](char **error) { return bigip_writer_open_rest(&native, resolver(secrets), error); });
    }

    /**
     * Opens a writer that uses your driver, and reads the identity of the device. The writer shares the
     * driver, and puts the value of a secret in the body of the request. See @ref cpp_driver_example.
     * @throws std::runtime_error If the connection fails. An exception from the driver is nested in it.
     */
    explicit Writer(const std::shared_ptr<RestDriver> &driver, const std::optional<SecretSource> &secrets = std::nullopt) {
        const auto native = detail::make_driver(driver);
        open([&](char **error) { return bigip_writer_open_driver(native.get(), resolver(secrets), error); });
    }

    /**
     * Makes a writer that runs tmsh over SSH. The connection opens at the first write. The value of a
     * secret goes to the standard input of tmsh, and never in a command.
     */
    explicit Writer(const SshOptions &options, const std::optional<SecretSource> &secrets = std::nullopt) {
        const auto host = detail::managed_string(options.host);
        const auto username = detail::managed_string(options.username);
        const auto password = detail::managed_string(options.password);
        const auto known_hosts = detail::managed_string(options.known_hosts);
        const bigip_ssh_options native{host.c_str(), username.c_str(), password.c_str(), known_hosts.c_str(),
                                       options.port};
        open([&](char **error) { return bigip_writer_open_ssh(&native, resolver(secrets), error); });
    }

    /**
     * @anchor write_secret_cpp
     * Writes a secret to one field of an object that exists, and makes sure that the device encrypted
     * it. The writer gets the value from its resolver immediately before it sends the change. This does
     * not save the configuration.
     * @param component Type of the object in tmsh, such as `ltm monitor http`.
     * @param object Full path of the object, such as `/Common/probe`.
     * @param field Name of the field in REST or in tmsh, such as `password`.
     * @param token Secret. Do not put the value in it.
     * @throws SecretError If the value is not available or is not on the device.
     * @throws std::invalid_argument If the field is not for a secret, or another argument is not correct.
     * @deprecated Use a secret field of a transaction: Transaction::secret(). This name goes in the next minor version.
     */
    [[deprecated("use a secret field of a transaction: bigip::Transaction::secret")]]
    SecretState write_secret(std::string_view component, std::string_view object, std::string_view field,
                             const SecretToken &token) const;

private:
    friend class TmshWriter;

    static const bigip_secret_resolver *resolver(const std::optional<SecretSource> &secrets) {
        return secrets ? secrets->resolver_.get() : nullptr;
    }

    template <typename Open>
    void open(Open make) {
        const detail::NativeCall call;
        char *message = nullptr;
        writer_.reset(make(&message));
        const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
        if (!writer_) call.fail(std::runtime_error(error ? error.get() : "Cannot open a BIG-IP connection for writes"));
    }

    std::unique_ptr<const bigip_writer, decltype(&bigip_writer_free)> writer_{nullptr, bigip_writer_free};
};

}
#endif
