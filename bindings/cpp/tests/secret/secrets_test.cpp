// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#undef NDEBUG
#include <cassert>
#include <type_traits>

// This program uses older calls. They go in the next minor version: use Transaction::secret.
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic ignored "-Wdeprecated-declarations"
#endif

static const std::string secret = "sentinel-hunter2";
static const std::string toml = R"(
[sources.vault-prod]
kind = "vault"
address = "https://vault.shop.example:8200"
allow = [{ application = "checkout", locations = ["kv/shop/*"] }]
[secrets.checkout-probe]
source = "vault-prod"
secret = "kv/shop/probe#password"
version = "3"
)";
static const bigip::SecretToken probe{"checkout-probe"};

template <typename Call>
static bigip::SecretReason reason(Call call) {
    try {
        call();
    } catch (const bigip::SecretError &error) {
        assert(std::string(error.what()).find(secret) == std::string::npos);
        return error.reason();
    }
    return {};
}

static bigip::SecretAgent answers(const std::string &value) {
    return {bigip::SecretMap(toml), {{"vault", [value](const bigip::SecretLookup &) { return value; }}}};
}

// Gives the location as the value, and counts the calls and the objects.
class Store : public bigip::SecretResolver {
public:
    explicit Store(std::shared_ptr<int> calls) : calls_(std::move(calls)) {}
    std::optional<bigip::SecretValue> resolve(const bigip::SecretLookup &lookup) override {
        ++*calls_;
        if (lookup.location == "absent") return std::nullopt;
        if (lookup.location == "broken") throw std::out_of_range(secret);
        return std::string(lookup.location);
    }

private:
    std::shared_ptr<int> calls_;
};

// Returns the text of the exception that is nested in the error of the library.
template <typename Cause, typename Call>
static std::string cause(Call call) {
    try {
        call();
    } catch (const bigip::SecretError &error) {
        try {
            std::rethrow_if_nested(error);
        } catch (const Cause &cause) {
            return cause.what();
        }
    }
    return {};
}

static void check_resolvers() {
    using bigip::SecretReason;
    static_assert(std::is_convertible_v<bigip::EnvSecretResolver, bigip::SecretSource>);
    static_assert(std::is_convertible_v<Store, std::optional<bigip::SecretSource>>);
    static_assert(!std::is_convertible_v<std::string, bigip::SecretSource>);
    static_assert(!std::is_convertible_v<std::string, bigip::SecretToken>); // a token is never plain text
    const auto calls = std::make_shared<int>(0);
    {
        const bigip::SecretSource store = Store(calls);
        assert(bigip::resolve_secret(store, {"checkout-probe"}).reveal() == "checkout-probe");
        assert(reason([&] { bigip::resolve_secret(store, {"absent"}); }) == SecretReason::not_found);
        assert(reason([&] { bigip::resolve_secret(store, {"broken"}); }) == SecretReason::resolver_failed);
        assert(cause<std::out_of_range>([&] { bigip::resolve_secret(store, {"broken"}); }) == secret);

        const char *given[] = {"program", "--secret", "checkout-probe=sentinel-hunter2"};
        bigip::ChainSecretResolver chain{bigip::ArgumentSecretResolver(3, given), store};
        assert(chain.resolve({"checkout-probe"})->reveal() == secret && *calls == 4);
        assert(chain.resolve({"kv/shop/api#key"})->reveal() == "kv/shop/api#key" && !chain.resolve({"absent"}));
        bool direct = false;
        try {
            chain.resolve({"broken"});
        } catch (const std::out_of_range &error) { // a direct request has the exception itself
            direct = error.what() == secret;
        }
        assert(direct);
        // The last error does not stay for the next request.
        const bigip::KeyValueSecretResolver missing("absent.properties");
        assert(cause<std::runtime_error>([&] { bigip::resolve_secret(missing, {"checkout-probe"}); }) ==
               "No such file or directory (os error 2)");
        assert(reason([&] { bigip::resolve_secret(bigip::ChainSecretResolver{missing, store}, {"checkout-probe"}); }) ==
               SecretReason::resolver_failed);
        assert(bigip::resolve_secret([](const auto &) { return secret; }, {"any"}).reveal() == secret);
        // A resolver can use another one. An error that has a reason keeps it.
        const auto inner = [store](const bigip::SecretLookup &) { return bigip::resolve_secret(store, {"absent"}); };
        assert(reason([&] { bigip::resolve_secret(inner, {"any"}); }) == SecretReason::not_found);
        assert(calls.use_count() == 2);
    }
    assert(calls.use_count() == 1); // the library released the store

    bool refused = false;
    const char *incorrect[] = {"program", "--secret", "sentinel-hunter2"};
    try {
        bigip::ArgumentSecretResolver(3, incorrect);
    } catch (const std::invalid_argument &error) {
        refused = std::string(error.what()).find(secret) == std::string::npos;
    }
    assert(refused);
}

// bindings/tests/test_write_secret.py has a device that gets the secret.
static void check_writer(const bigip::SecretAgent &agent) {
    const bigip::Writer writer(bigip::SshOptions{"127.0.0.1", "writer", "fixture", "absent", 1},
                               agent.for_application("checkout"));
    const auto write = [&](std::string_view field, const bigip::SecretToken &token) {
        writer.write_secret("ltm monitor http", "/Common/probe", field, token);
    };
    assert(reason([&] { write("password", probe); }) == bigip::SecretReason::not_written);
    assert(reason([&] { write("password", {secret + "!"}); }) == bigip::SecretReason::invalid_token);
    bool refused = false, closed = false;
    try {
        write("description", probe);
    } catch (const std::invalid_argument &) {
        refused = true;
    }
    try {
        bigip::Writer(bigip::RestOptions{"127.0.0.1", "writer", "fixture", 1});
    } catch (const std::runtime_error &error) {
        closed = std::string(error.what()).find("fixture") == std::string::npos;
    }
    assert(refused && closed);
}

static void check_value() {
    static_assert(!std::is_copy_constructible_v<bigip::SecretValue>);
    static_assert(!std::is_copy_assignable_v<bigip::SecretValue>);
    static_assert(std::is_nothrow_move_constructible_v<bigip::SecretValue>);
    for (const auto &text : {std::string("short"), std::string(100, 'x')}) {
        auto given = text;
        bigip::SecretValue value(std::move(given));
        // The constructor overwrote the string. NOLINTNEXTLINE(bugprone-use-after-move)
        assert(given == std::string(text.size(), '\0') && value.reveal() == text);
        auto moved = std::move(value);
        assert(moved.reveal() == text && value.reveal().empty()); // NOLINT(bugprone-use-after-move)
        value = std::move(moved);
        assert(value.reveal() == text && moved.reveal().empty()); // NOLINT(bugprone-use-after-move)
    }
}

int main() {
    check_value();
    check_resolvers();
    assert(probe.text() == "checkout-probe");
    const bigip::SecretToken direct{"kv/shop/other", "vault-prod", "12"};
    assert(direct.text() == "kv/shop/other in vault-prod version 12");

    const bigip::SecretMap map(toml);
    assert(map.sources().at("vault-prod") == "vault" && map.names() == std::vector<std::string>{"checkout-probe"});
    assert(map.json().find("\"kv/shop/*\"") != std::string::npos);
    const auto lookup = map.lookup("checkout", probe);
    assert(lookup.kind == "vault" && lookup.location == "kv/shop/probe#password" && lookup.version == "3");
    assert(lookup.settings.size() == 1 && lookup.settings.at("address") == "https://vault.shop.example:8200");
    assert(!map.lookup("checkout", {"kv/shop/other", "vault-prod"}).version);
    for (const auto &text : {"token = " + secret, toml + "password = \"" + secret + '"', std::string("\0", 1)}) {
        bool refused = false;
        try {
            bigip::SecretMap{text};
        } catch (const std::invalid_argument &error) {
            refused = std::string(error.what()).find(secret) == std::string::npos;
        }
        assert(refused);
    }

    using bigip::SecretReason;
    assert(reason([&] { map.lookup("bank", probe); }) == SecretReason::not_allowed);
    assert(reason([&] { map.lookup("checkout", {"other"}); }) == SecretReason::unknown_secret);
    assert(reason([&] { map.lookup("checkout", {"kv", "other"}); }) == SecretReason::unknown_source);
    assert(reason([&] { map.lookup("checkout", {"kv/shop/../a", "vault-prod"}); }) == SecretReason::invalid_location);
    assert(reason([&] { map.lookup("checkout", {secret + "!"}); }) == SecretReason::invalid_token);
    assert(bigip::reason_name(SecretReason::not_allowed) == "not_allowed");

    const auto agent = answers(secret);
    agent.check("checkout", probe);
    assert(agent.get("checkout", probe).reveal() == secret && agent.map().names() == map.names());
    assert(reason([] { answers("").check("checkout", probe); }) == SecretReason::invalid_value);
    assert(reason([] { answers("$M$ab$" + secret).check("checkout", probe); }) == SecretReason::invalid_value);
    assert(reason([&] { bigip::SecretAgent(map, {}).check("checkout", probe); }) == SecretReason::no_resolver);

    const auto shop = agent.for_application("checkout");
    assert(bigip::resolve_secret(shop, probe).reveal() == secret);
    assert(reason([&] { bigip::resolve_secret(agent.for_application("bank"), probe); }) == SecretReason::not_allowed);
    check_writer(agent);

    const bigip::SecretAgent absent(map, {{"vault", [](const bigip::SecretLookup &) { return std::nullopt; }}});
    assert(reason([&] { absent.check("checkout", probe); }) == SecretReason::not_found);
    // A chain asks the next resolver if the source does not have the secret, but not after a refusal.
    const auto next = [](const bigip::SecretLookup &) { return secret; };
    assert(bigip::resolve_secret(bigip::ChainSecretResolver{absent.for_application("checkout"), next}, probe).reveal() ==
           secret);
    assert(reason([&] { bigip::resolve_secret(bigip::ChainSecretResolver{absent.for_application("bank"), next}, probe); }) ==
           SecretReason::not_allowed);
    const bigip::SecretAgent broken(map, {{"vault", [](const bigip::SecretLookup &) -> bigip::SecretValue {
        throw std::out_of_range(secret);
    }}});
    assert(reason([&] { broken.check("checkout", probe); }) == SecretReason::resolver_failed);
    assert(cause<std::out_of_range>([&] { broken.check("checkout", probe); }) == secret);
    assert(cause<std::out_of_range>([&] { bigip::resolve_secret(broken.for_application("checkout"), probe); }) == secret);
}
