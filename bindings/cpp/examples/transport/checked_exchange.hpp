// SPDX-License-Identifier: MIT

// An HTTP client that uses libcurl, for the examples that send requests with their own client.
//
// The library makes each request and checks each answer. The client only sends.

#pragma once

#include "cpp/bigip.hpp"
#include <curl/curl.h>
#include <cstdlib>
#include <iostream>

// A driver for one device. Each request has its own connection.
class CurlDriver : public bigip::Exchange {
public:
    CurlDriver(std::string origin, std::string username, std::string password, const char *ca)
        : origin_(std::move(origin)), username_(std::move(username)), password_(std::move(password)),
          ca_(ca) {}

    bool verifies_tls() const override { return true; }

    bigip::RestAnswer send(const bigip::RestMessage &request) override {
        const std::unique_ptr<CURL, decltype(&curl_easy_cleanup)> handle(curl_easy_init(), curl_easy_cleanup);
        CURL *curl = handle.get();
        if (!curl) throw std::bad_alloc();
        std::unique_ptr<curl_slist, decltype(&curl_slist_free_all)> headers(nullptr, curl_slist_free_all);
        // Copy the headers of the request.
        for (const auto &[name, value] : request.headers) {
            const auto header = std::string(name) + ": " + std::string(value);
            auto *longer = curl_slist_append(headers.get(), header.c_str());
            if (!longer) throw std::bad_alloc();
            static_cast<void>(headers.release());
            headers.reset(longer);
        }
        bigip::RestAnswer answer{};
        const auto url = origin_ + std::string(request.target);
        const std::string method(request.method);
        // Send the request one time, with a time limit. The client does not follow a redirect.
        curl_easy_setopt(curl, CURLOPT_URL, url.c_str());
        curl_easy_setopt(curl, CURLOPT_CUSTOMREQUEST, method.c_str());
        curl_easy_setopt(curl, CURLOPT_HTTPHEADER, headers.get());
        curl_easy_setopt(curl, CURLOPT_USERAGENT, "shop-release/1");
        curl_easy_setopt(curl, CURLOPT_USERNAME, username_.c_str());
        curl_easy_setopt(curl, CURLOPT_PASSWORD, password_.c_str());
        curl_easy_setopt(curl, CURLOPT_TIMEOUT, 30L);
        if (ca_) curl_easy_setopt(curl, CURLOPT_CAINFO, ca_);
        curl_easy_setopt(curl, CURLOPT_WRITEFUNCTION, add_body);
        curl_easy_setopt(curl, CURLOPT_WRITEDATA, &answer.body);
        if (!request.body.empty()) {
            // libcurl reads the body from this memory, and makes no copy of it.
            curl_easy_setopt(curl, CURLOPT_POSTFIELDSIZE_LARGE, static_cast<curl_off_t>(request.body.size()));
            curl_easy_setopt(curl, CURLOPT_POSTFIELDS, request.body.data());
        }
        // If the request fails, throw. The library then reports that the result is not known.
        if (const auto code = curl_easy_perform(curl); code != CURLE_OK) {
            throw std::runtime_error(curl_easy_strerror(code));
        }
        // Give the status and all the headers to the library.
        long status = 0;
        curl_easy_getinfo(curl, CURLINFO_RESPONSE_CODE, &status);
        answer.status = static_cast<std::uint16_t>(status);
        curl_header *header = nullptr;
        while ((header = curl_easy_nextheader(curl, CURLH_HEADER, -1, header)) != nullptr) {
            answer.headers.emplace_back(header->name, header->value);
        }
        return answer;
    }

private:
    static std::size_t add_body(char *data, std::size_t size, std::size_t count, void *body) noexcept {
        try {
            static_cast<std::string *>(body)->append(data, size * count);
            return size * count;
        } catch (...) {
            return 0;
        }
    }

    std::string origin_, username_, password_;
    const char *ca_;
};

inline std::string required_env(const char *name) {
    const auto *value = std::getenv(name);
    if (!value || !*value) throw std::invalid_argument(std::string("Set ") + name);
    return value;
}

// Makes the client for the device in the environment. libcurl verifies the certificate of the device.
inline std::shared_ptr<CurlDriver> verified_driver() {
    const auto *port = std::getenv("BIGIP_REST_PORT");
    auto host = required_env("BIGIP_HOST");
    if (host.front() != '[' && host.find(':') != std::string::npos) host = "[" + host + "]";
    return std::make_shared<CurlDriver>("https://" + host + ":" + (port ? port : "443"),
        required_env("BIGIP_USERNAME"), required_env("BIGIP_PASSWORD"), std::getenv("BIGIP_CA_FILE"));
}

// Writes a secret to one field of an object in a transaction.
inline void checked_secret(const std::shared_ptr<CurlDriver> &driver, const bigip::SecretSource &secrets,
                           std::string component, std::string_view object, std::string_view field,
                           const bigip::SecretToken &token) {
    // The kind "ltm/monitor/http" is the tmsh component "ltm monitor http".
    auto kind = component;
    for (auto &character : kind) if (character == ' ') character = '/';

    // Keep the journal in a directory, so the program can continue after a crash.
    // The resolver gives the value of the secret just before the library sends it.
    auto providers = bigip::Providers::journal(required_env("BIGIP_JOURNAL"));
    providers.secrets(secrets);
    bigip::Drivers drivers;
    auto connection = bigip::transport::Connection::exchange(driver).with_account(required_env("BIGIP_USERNAME"));
    const auto authority = required_env("BIGIP_HOST") + ":" + (std::getenv("BIGIP_REST_PORT") ? std::getenv("BIGIP_REST_PORT") : "443");
    drivers.add(authority, bigip::Driver::rest(connection));

    // Set the field to the token. The transaction has only the name of the secret.
    const auto adaptor = bigip::Adaptor::open(drivers, providers);
    const auto device = adaptor.device(authority);
    const auto key = device.key(kind, object);
    auto tx = device.transaction();
    tx.secret(key, {field}, token);
    // The library cannot read the old secret, so it cannot put it back. Accept this.
    tx.accept_irreversible();
    // Change the device. The library then reads the field, and makes sure that the value is encrypted.
    const auto outcome = tx.commit();
    std::cout << field << " of " << component << ' ' << object << ": "
              << (outcome.committed() ? "committed" : "unchanged") << '\n';
}
