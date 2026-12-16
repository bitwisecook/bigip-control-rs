// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_SECRETS_HPP
#define TCL_LSP_BIGIP_SECRETS_HPP

#include "archive.hpp"

#include <cstddef>
#include <exception>
#include <functional>
#include <initializer_list>
#include <map>
#include <type_traits>
#include <utility>

namespace bigip {

/**
 * Says which secret a field uses, without its value. In the JSON of a manifest, write
 * `{"secret": "checkout-probe"}` in place of the value. The other fields have the same names.
 */
struct SecretToken {
    std::string secret; /**< Name of the secret, or its location if there is a source. */
    std::optional<std::string> source = std::nullopt; /**< Name of the source with the location. */
    std::optional<std::string> version = std::nullopt; /**< Version. If it is empty, the store selects it. */

    /** Returns the token as text for people. */
    std::string text() const {
        return secret + (source ? " in " + *source : "") + (version ? " version " + *version : "");
    }
};

/** Why a secret is not available, or why it is not on the device. */
enum class SecretReason : std::uint32_t {
    unknown_secret = BIGIP_SECRET_UNKNOWN, /**< The map has no secret with this name. */
    unknown_source = BIGIP_SECRET_UNKNOWN_SOURCE, /**< The map has no source with this name. */
    not_allowed = BIGIP_SECRET_NOT_ALLOWED, /**< The source does not permit this application to use this location. */
    invalid_location = BIGIP_SECRET_INVALID_LOCATION, /**< The location has an empty, `.` or `..` part. */
    invalid_token = BIGIP_SECRET_INVALID_TOKEN, /**< The token has text that is not permitted. */
    no_resolver = BIGIP_SECRET_NO_RESOLVER, /**< The writer has no resolver, or the agent has none for this kind. */
    not_found = BIGIP_SECRET_NOT_FOUND, /**< The resolver does not have the secret. */
    resolver_failed = BIGIP_SECRET_RESOLVER_FAILED, /**< The resolver threw an exception. */
    invalid_value = BIGIP_SECRET_INVALID_VALUE, /**< The value is empty, is not text or starts with `$M$`. */
    not_written = BIGIP_SECRET_NOT_WRITTEN, /**< The writer did not send the change. */
    refused = BIGIP_SECRET_REFUSED, /**< The device refused the change. */
    uncertain = BIGIP_SECRET_UNCERTAIN, /**< The device possibly has the value. Read the object before you write again. */
    unconfirmed = BIGIP_SECRET_UNCONFIRMED, /**< The device accepted the value, but the read after the write failed. */
    not_encrypted = BIGIP_SECRET_NOT_ENCRYPTED /**< The device shows the clear text. Replace the secret at its source. */
};

/** Returns the name of a reason, such as `not_allowed`. */
inline std::string_view reason_name(SecretReason reason) noexcept {
    const char *name = bigip_secret_reason_name(static_cast<bigip_secret_reason>(reason));
    return name ? name : "";
}

/**
 * A secret is not available or is not on the device. If a resolver threw an exception, use
 * std::rethrow_if_nested() to get it. The message does not have its text, because a resolver can
 * repeat a part of the answer from the store. Do not write that exception to a log.
 */
class SecretError : public std::runtime_error {
public:
    /// Makes an error from a reason and a message.
    SecretError(SecretReason reason, const std::string &message) : std::runtime_error(message), reason_(reason) {}
    /** Returns the reason. */
    SecretReason reason() const noexcept { return reason_; }

private:
    SecretReason reason_;
};

/**
 * What a resolver needs to get one secret. Without a SecretMap, the location is the text of the
 * token, and the kind, the settings and the application are empty.
 */
struct SecretLookup {
    std::string location; /**< Where the secret is, such as its path in a store or its name. */
    std::string source = {}; /**< Name of the source in the token or in the map, or empty text. */
    std::optional<std::string> version = std::nullopt; /**< Version to get. If it is empty, the store selects it. */
    std::string kind = {}; /**< Kind of the source in the map, such as `vault`. */
    std::map<std::string, std::string> settings = {}; /**< Other fields of the source, such as its address and role. */
    std::string application = {}; /**< Application that uses the secret. */
};

/**
 * Value of one secret. You can move it but not copy it. The destructor overwrites the memory. A
 * copy that you make from reveal() does not have this protection.
 */
class SecretValue {
public:
    /** Copies the text, and overwrites the string. The conversion lets a resolver return a string. */
    SecretValue(std::string &&text) : data_(text.begin(), text.end()) { wipe(text.data(), text.size()); }
    /** Takes the memory of the other value. */
    SecretValue(SecretValue &&other) noexcept : data_(std::move(other.data_)) { other.data_.clear(); }
    /** Overwrites this value, and takes the memory of the other one. */
    SecretValue &operator=(SecretValue &&other) noexcept {
        if (this != &other) {
            wipe(data_.data(), data_.size());
            data_ = std::move(other.data_);
            other.data_.clear();
        }
        return *this;
    }
    ~SecretValue() { wipe(data_.data(), data_.size()); }

    /** Returns the secret. The view is valid until the value is moved or destroyed. */
    std::string_view reveal() const noexcept { return {data_.data(), data_.size()}; }

private:
    static void wipe(volatile char *data, std::size_t size) noexcept {
        for (std::size_t i = 0; i < size; ++i) data[i] = '\0';
    }

    // A moved std::string can leave a short text in the old object. A moved vector cannot.
    std::vector<char> data_;
};

/**
 * Gets secrets from one place, such as a store or a file. Make a subclass for your store, and give
 * it to a Writer. A function with the same argument and result is also a resolver.
 *
 * The writer calls it one time for each secret. Use a time limit for each request to the store. If
 * more than one thread uses the resolver, it must permit this. See @ref cpp_write_secret_example.
 */
class SecretResolver {
public:
    virtual ~SecretResolver() = default;
    /**
     * Returns the value, or std::nullopt if this place does not have the secret. Throw an exception
     * if the place cannot answer.
     */
    virtual std::optional<SecretValue> resolve(const SecretLookup &lookup) = 0;
};

namespace detail {
using SecretFunction = std::function<std::optional<SecretValue>(const SecretLookup &)>;
using SecretResolverHandle = std::shared_ptr<const bigip_secret_resolver>;

inline SecretLookup secret_lookup(const bigip_secret_lookup &native) {
    SecretLookup lookup{native.location, native.source,
                        native.version ? std::optional<std::string>(native.version) : std::nullopt,
                        native.kind, {}, native.application};
    for (std::size_t i = 0; i < native.setting_count; ++i) {
        lookup.settings.emplace(native.settings[i].name, native.settings[i].value);
    }
    return lookup;
}

inline bool call_resolver(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) noexcept {
    try {
        const auto value = (*static_cast<const SecretFunction *>(context))(secret_lookup(*lookup));
        return !value || bigip_secret_answer_set(answer, value->reveal().data(), value->reveal().size());
    } catch (...) {
        callback_exception() = std::current_exception();
        return false;
    }
}

inline void free_resolver(void *context) noexcept { delete static_cast<SecretFunction *>(context); }

template <typename Make>
SecretResolverHandle make_resolver(Make make) {
    char *message = nullptr;
    SecretResolverHandle resolver(make(&message), bigip_secret_resolver_free);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!resolver) throw std::invalid_argument(error ? error.get() : "Cannot make the secret resolver");
    return resolver;
}

/** Keeps the text of a token while C uses it. */
class NativeSecretToken {
public:
    explicit NativeSecretToken(const SecretToken &token)
        : secret_(managed_string(token.secret)), source_(managed_string(token.source.value_or(""))),
          version_(managed_string(token.version.value_or(""))),
          native_{secret_.c_str(), token.source ? source_.c_str() : nullptr,
                  token.version ? version_.c_str() : nullptr} {}
    NativeSecretToken(const NativeSecretToken &) = delete;
    NativeSecretToken &operator=(const NativeSecretToken &) = delete;
    const bigip_secret_token *get() const noexcept { return &native_; }

private:
    std::string secret_, source_, version_;
    bigip_secret_token native_;
};

/** Throws the error of a request. An error that already has a reason keeps it. */
[[noreturn]] inline void throw_secret_error(bigip_secret_reason reason, const std::string &message) {
    if (reason == BIGIP_SECRET_INVALID_ARGUMENT) throw std::invalid_argument(message);
    const SecretError error(static_cast<SecretReason>(reason), message);
    const auto cause = std::exchange(callback_exception(), nullptr);
    if (!cause) throw error;
    try {
        std::rethrow_exception(cause);
    } catch (const SecretError &) {
        throw;
    } catch (...) {
        std::throw_with_nested(error);
    }
}

/** Calls a C function with outputs for the reason and the message, and throws if it returns nothing. */
template <typename Call>
auto secret_request(Call call) {
    callback_exception() = nullptr;
    bigip_secret_reason reason{};
    char *message = nullptr;
    auto result = call(&reason, &message);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!result) throw_secret_error(reason, error ? error.get() : "Cannot get the secret");
    return result;
}

inline SecretValue secret_value(const bigip_secret_value *native) {
    const std::unique_ptr<const bigip_secret_value, decltype(&bigip_secret_value_free)> value(
        native, bigip_secret_value_free);
    const auto bytes = bigip_secret_value_bytes(value.get());
    return bytes.length ? std::string(reinterpret_cast<const char *>(bytes.data), bytes.length) : std::string{};
}

/** Resolver that the C library has. */
class NativeSecretResolver : public SecretResolver {
public:
    /**
     * Returns the value, or std::nullopt if this place does not have the secret.
     * @throws std::runtime_error If the place cannot answer. The message does not have a value.
     */
    std::optional<SecretValue> resolve(const SecretLookup &lookup) override {
        const auto location = managed_string(lookup.location);
        const auto source = managed_string(lookup.source);
        const auto version = managed_string(lookup.version.value_or(""));
        const auto kind = managed_string(lookup.kind);
        const auto application = managed_string(lookup.application);
        std::vector<bigip_secret_setting> settings;
        for (const auto &[name, value] : lookup.settings) settings.push_back({name.c_str(), value.c_str()});
        const bigip_secret_lookup native{source.c_str(), kind.c_str(), location.c_str(),
                                         lookup.version ? version.c_str() : nullptr, application.c_str(),
                                         settings.data(), settings.size()};
        bigip_secret_reason reason{};
        char *message = nullptr;
        const auto *value = bigip_secret_resolver_resolve(resolver_.get(), &native, &reason, &message);
        const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
        if (value) return secret_value(value);
        if (reason == BIGIP_SECRET_NOT_FOUND) return std::nullopt;
        const std::string text = error ? error.get() : "The secret resolver failed";
        if (reason != BIGIP_SECRET_RESOLVER_FAILED) throw_secret_error(reason, text);
        // The caller asked this resolver and not a writer, so the exception needs no other error.
        if (const auto cause = std::exchange(callback_exception(), nullptr)) std::rethrow_exception(cause);
        throw std::runtime_error(text);
    }

protected:
    /** Shares a resolver of the C library. */
    explicit NativeSecretResolver(SecretResolverHandle resolver) : resolver_(std::move(resolver)) {}

private:
    SecretResolverHandle resolver_;
};
}

/**
 * Resolver that a writer, a chain or an agent uses. It converts from a subclass of SecretResolver,
 * and from a function such as a lambda. A copy shares the resolver.
 */
class SecretSource {
public:
    /** Takes a copy of a SecretResolver or of a function. */
    template <typename Source, typename Type = std::decay_t<Source>,
              typename = std::enable_if_t<std::is_base_of_v<SecretResolver, Type> ||
                                          std::is_constructible_v<detail::SecretFunction, Source>>>
    SecretSource(Source &&source) {
        std::unique_ptr<detail::SecretFunction> function;
        if constexpr (std::is_base_of_v<SecretResolver, Type>) {
            function = std::make_unique<detail::SecretFunction>(
                [resolver = std::make_shared<Type>(std::forward<Source>(source))](const SecretLookup &lookup) {
                    return resolver->resolve(lookup);
                });
        } else {
            function = std::make_unique<detail::SecretFunction>(std::forward<Source>(source));
        }
        resolver_ = detail::make_resolver([&function](char **error) {
            const auto *resolver =
                bigip_secret_resolver_new(detail::call_resolver, function.get(), detail::free_resolver, error);
            if (resolver) static_cast<void>(function.release()); // the library frees it
            return resolver;
        });
    }

private:
    friend class ChainSecretResolver;
    friend class SecretAgent;
    friend class Writer;
    friend SecretValue resolve_secret(const SecretSource &source, const SecretToken &token);

    explicit SecretSource(detail::SecretResolverHandle resolver) : resolver_(std::move(resolver)) {}

    detail::SecretResolverHandle resolver_;
};

/**
 * Gets secrets from the environment variables of the program. The secret `checkout-probe` is in
 * `CHECKOUT_PROBE`, and `kv/shop/api#key` is in `KV_SHOP_API_KEY`.
 */
class EnvSecretResolver : public detail::NativeSecretResolver {
public:
    /**
     * Puts the prefix, such as `SHOP_`, in front of each name. Use one if a person that you do not
     * trust can write the tokens.
     */
    explicit EnvSecretResolver(std::string_view prefix = "")
        : NativeSecretResolver(detail::make_resolver([text = detail::managed_string(prefix)](char **error) {
              return bigip_secret_resolver_env(text.c_str(), error);
          })) {}
};

/**
 * Gets secrets from a `.env` file. The names are the same as for EnvSecretResolver. It reads the
 * file for each secret. Make sure that only your account can read the file. For the form of a line,
 * see bigip_secret_resolver_dotenv().
 */
class DotEnvSecretResolver : public detail::NativeSecretResolver {
public:
    /** Uses this file. The prefix goes in front of each name. */
    explicit DotEnvSecretResolver(std::string_view path = ".env", std::string_view prefix = "")
        : NativeSecretResolver(detail::make_resolver(
              [file = detail::managed_string(path), text = detail::managed_string(prefix)](char **error) {
                  return bigip_secret_resolver_dotenv(file.c_str(), text.c_str(), error);
              })) {}
};

/**
 * Gets secrets from a file with one `name=value` on each line. The name is the exact text of the
 * token, and quotes have no special meaning. It reads the file for each secret. Make sure that only
 * your account can read the file.
 */
class KeyValueSecretResolver : public detail::NativeSecretResolver {
public:
    /** Uses this file. */
    explicit KeyValueSecretResolver(std::string_view path)
        : NativeSecretResolver(detail::make_resolver([file = detail::managed_string(path)](char **error) {
              return bigip_secret_resolver_key_value(file.c_str(), error);
          })) {}
};

/**
 * Gets secrets from the arguments of the program: `--secret NAME=VALUE` or `--secret=NAME=VALUE`.
 * The name is the exact text of the token. Other users of the computer can see the arguments of a
 * program, so use this only for a test.
 */
class ArgumentSecretResolver : public detail::NativeSecretResolver {
public:
    /**
     * Copies the secrets from the arguments of main(), and ignores `argv[0]`.
     * @throws std::invalid_argument If an argument after `--secret` is not correct.
     */
    ArgumentSecretResolver(int argc, const char *const *argv)
        : NativeSecretResolver(detail::make_resolver([argc, argv](char **error) {
              return bigip_secret_resolver_arguments(argc, const_cast<char *const *>(argv), error);
          })) {}
};

/**
 * Asks other resolvers in order, and returns the first value. It asks the next one only if a
 * resolver does not have the secret. A resolver that fails stops the search, because the next one
 * can have an old value.
 */
class ChainSecretResolver : public detail::NativeSecretResolver {
public:
    /** Uses these resolvers, in this order. */
    ChainSecretResolver(std::initializer_list<SecretSource> resolvers)
        : NativeSecretResolver(detail::make_resolver([&resolvers](char **error) {
              std::vector<const bigip_secret_resolver *> natives;
              for (const auto &resolver : resolvers) natives.push_back(resolver.resolver_.get());
              return bigip_secret_resolver_chain(natives.data(), natives.size(), error);
          })) {}
};

/**
 * Gets the value of a token as a Writer does. Use this if your program sends secrets to the device
 * itself, and destroy the value immediately after the request.
 * @throws SecretError If the resolver does not give a permitted value.
 */
inline SecretValue resolve_secret(const SecretSource &source, const SecretToken &token) {
    const detail::NativeSecretToken native(token);
    return detail::secret_value(detail::secret_request([&](auto *reason, char **error) {
        return bigip_secret_resolver_get(source.resolver_.get(), native.get(), reason, error);
    }));
}

/** How a device shows a field after the write. */
enum class SecretState : std::uint32_t {
    encrypted = BIGIP_SECRET_STATE_ENCRYPTED, /**< The device shows text that it encrypted with its master key. */
    /**
     * The device accepted the change, but it does not show the field. REST also ignores a field that
     * the object does not have, so examine the name of the field.
     */
    not_shown = BIGIP_SECRET_STATE_NOT_SHOWN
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
     */
    SecretState write_secret(std::string_view component, std::string_view object, std::string_view field,
                             const SecretToken &token) const {
        const auto type = detail::managed_string(component);
        const auto path = detail::managed_string(object);
        const auto name = detail::managed_string(field);
        const detail::NativeSecretToken native(token);
        const bigip_secret_field target{type.c_str(), path.c_str(), name.c_str()};
        return static_cast<SecretState>(detail::secret_request([&](auto *reason, char **error) {
            return bigip_write_secret(writer_.get(), &target, native.get(), reason, error);
        }));
    }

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

/**
 * Says where an agent gets each secret, and which application can use it. You maintain the map on
 * the agent. It has no secret value. A copy shares the native map.
 */
class SecretMap {
public:
    /**
     * Reads a map from TOML text. See @ref cpp_secrets_example for a full program.
     * @throws std::invalid_argument If the map is not correct. The message does not repeat the
     *     text, because the text can have a secret in the wrong place.
     */
    explicit SecretMap(std::string_view toml) {
        const auto text = detail::managed_string(toml);
        char *message = nullptr;
        map_.reset(bigip_secret_map_parse(text.c_str(), &message), bigip_secret_map_free);
        const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
        if (!map_) throw std::invalid_argument(error ? error.get() : "Cannot read the secret map");
        bigip_secret_map_source source{};
        for (std::size_t i = 0; bigip_secret_map_source_at(map_.get(), i, &source); ++i) {
            sources_.emplace(source.name, source.kind);
        }
        for (std::size_t i = 0; const char *name = bigip_secret_map_name_at(map_.get(), i); ++i) {
            names_.emplace_back(name);
        }
    }

    /** Returns the kind of each source, by the name of the source. */
    const std::map<std::string, std::string> &sources() const noexcept { return sources_; }
    /** Returns the names that a token can use without a source. */
    const std::vector<std::string> &names() const noexcept { return names_; }
    /**
     * Returns the map as a JSON object. Put it in the `agents` object of a fixture document, with
     * the name of its authority. The checks then refuse a secret that this agent does not supply.
     */
    std::string json() const { return bigip_secret_map_json(map_.get()); }

    /**
     * Finds the source and the location of a token. It does not connect to the source.
     * @throws SecretError If the map does not permit the lookup.
     */
    SecretLookup lookup(std::string_view application, const SecretToken &token) const {
        const auto user = detail::managed_string(application);
        const detail::NativeSecretToken native(token);
        const std::unique_ptr<const bigip_secret_lookup, decltype(&bigip_secret_lookup_free)> found(
            detail::secret_request([&](auto *reason, char **error) {
                return bigip_secret_map_lookup(map_.get(), user.c_str(), native.get(), reason, error);
            }),
            bigip_secret_lookup_free);
        return detail::secret_lookup(*found);
    }

private:
    friend class SecretAgent;
    std::shared_ptr<const bigip_secret_map> map_;
    std::map<std::string, std::string> sources_;
    std::vector<std::string> names_;
};

/**
 * Secret map with a resolver for each kind of source. Use it in a program that writes for more than
 * one application. A copy shares the resolvers. See @ref cpp_secrets_example for a full program.
 */
class SecretAgent {
public:
    /// Makes an agent. The key of each resolver is a kind in the map, such as `vault`.
    SecretAgent(SecretMap map, const std::map<std::string, SecretSource> &resolvers) : map_(std::move(map)) {
        std::vector<bigip_secret_agent_resolver> natives;
        for (const auto &[kind, resolver] : resolvers) natives.push_back({kind.c_str(), resolver.resolver_.get()});
        char *message = nullptr;
        agent_.reset(bigip_secret_agent_new(map_.map_.get(), natives.data(), natives.size(), &message),
                     bigip_secret_agent_free);
        const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
        if (!agent_) throw std::invalid_argument(error ? error.get() : "Cannot make the secret agent");
    }

    /** Returns the secret map. */
    const SecretMap &map() const noexcept { return map_; }

    /**
     * Returns the resolver for a Writer that writes for one application. An error of the agent goes
     * through the writer with its own reason. In a chain, the next resolver gets the request only if
     * the source does not have the secret.
     */
    SecretSource for_application(std::string_view application) const {
        const auto user = detail::managed_string(application);
        return SecretSource(detail::make_resolver([&](char **error) {
            return bigip_secret_agent_for_application(agent_.get(), user.c_str(), error);
        }));
    }

    /**
     * Makes sure that the agent can supply a secret now. It gets the value and discards it,
     * because only a read shows that the source gives the secret.
     * @throws SecretError If the agent cannot supply the secret.
     */
    void check(std::string_view application, const SecretToken &token) const {
        static_cast<void>(get(application, token));
    }

    /**
     * Gets the value of a secret. A Writer with a resolver from for_application() does this itself.
     * @throws SecretError If the agent cannot supply the secret.
     */
    SecretValue get(std::string_view application, const SecretToken &token) const {
        const auto user = detail::managed_string(application);
        const detail::NativeSecretToken native(token);
        return detail::secret_value(detail::secret_request([&](auto *reason, char **error) {
            return bigip_secret_agent_get(agent_.get(), user.c_str(), native.get(), reason, error);
        }));
    }

private:
    SecretMap map_;
    std::shared_ptr<const bigip_secret_agent> agent_;
};

/** Secrets that the agents of an estate must supply. */
struct EstateSecrets {
    std::string application; /**< Application of the manifest. */
    std::map<std::string, std::vector<SecretToken>> authorities; /**< Secrets of each authority that uses one. */
};

/**
 * @anchor estate_secrets_cpp
 * Finds the secrets in an estate manifest in JSON. It does not connect to a device. Before a
 * deployment, call SecretAgent::check() for each of them.
 * @throws std::invalid_argument If the manifest is not valid.
 * See @ref cpp_secrets_example for a full program.
 */
inline EstateSecrets estate_secrets(std::string_view manifest) {
    char *message = nullptr;
    const std::unique_ptr<const bigip_estate_secrets, decltype(&bigip_estate_secrets_free)> secrets(
        bigip_estate_secrets_new({reinterpret_cast<const std::uint8_t *>(manifest.data()), manifest.size()}, &message),
        bigip_estate_secrets_free);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!secrets) throw std::invalid_argument(error ? error.get() : "Cannot read the BIG-IP manifest");
    EstateSecrets result{bigip_estate_secrets_application(secrets.get()), {}};
    bigip_estate_secret item{};
    const auto optional = [](const char *text) {
        return text ? std::optional<std::string>(text) : std::nullopt;
    };
    for (std::size_t i = 0; bigip_estate_secret_at(secrets.get(), i, &item); ++i) {
        result.authorities[item.authority].push_back(
            {item.token.secret, optional(item.token.source), optional(item.token.version)});
    }
    return result;
}

}

#endif
