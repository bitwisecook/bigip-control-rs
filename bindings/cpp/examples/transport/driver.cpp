// SPDX-License-Identifier: MIT

// Reads a pool and writes a secret through a driver that uses libcurl.

#include "cpp/bigip.hpp"

#include <curl/curl.h>
#include <cstdlib>
#include <iostream>

// This program uses older calls. They go in the next minor version: use Device::load and Transaction::secret.
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic ignored "-Wdeprecated-declarations"
#endif

// A driver for one device. Each request has its own connection.
class CurlDriver : public bigip::RestDriver {
public:
    CurlDriver(std::string origin, std::string username, std::string password, bool verify_tls)
        : origin_(std::move(origin)), username_(std::move(username)), password_(std::move(password)),
          verify_tls_(verify_tls) {}

    // send() verifies the certificate. Only a test fixture on this host turns it off.
    bool verifies_tls() const override { return true; }

    bigip::RestAnswer send(const bigip::RestMessage &request) override {
        const std::unique_ptr<CURL, decltype(&curl_easy_cleanup)> handle(curl_easy_init(), curl_easy_cleanup);
        CURL *curl = handle.get();
        if (!curl) throw std::bad_alloc();
        std::unique_ptr<curl_slist, decltype(&curl_slist_free_all)> headers(nullptr, curl_slist_free_all);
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
        curl_easy_setopt(curl, CURLOPT_URL, url.c_str());
        curl_easy_setopt(curl, CURLOPT_CUSTOMREQUEST, method.c_str());
        curl_easy_setopt(curl, CURLOPT_HTTPHEADER, headers.get());
        curl_easy_setopt(curl, CURLOPT_USERAGENT, "shop-release/1");
        curl_easy_setopt(curl, CURLOPT_USERNAME, username_.c_str());
        curl_easy_setopt(curl, CURLOPT_PASSWORD, password_.c_str());
        curl_easy_setopt(curl, CURLOPT_TIMEOUT, 30L);
        curl_easy_setopt(curl, CURLOPT_SSL_VERIFYPEER, verify_tls_ ? 1L : 0L);
        curl_easy_setopt(curl, CURLOPT_SSL_VERIFYHOST, verify_tls_ ? 2L : 0L);
        curl_easy_setopt(curl, CURLOPT_WRITEFUNCTION, add_body);
        curl_easy_setopt(curl, CURLOPT_WRITEDATA, &answer.body);
        if (!request.body.empty()) {
            // libcurl reads the body from this memory, and makes no copy of it.
            curl_easy_setopt(curl, CURLOPT_POSTFIELDSIZE_LARGE, static_cast<curl_off_t>(request.body.size()));
            curl_easy_setopt(curl, CURLOPT_POSTFIELDS, request.body.data());
        }
        if (const auto code = curl_easy_perform(curl); code != CURLE_OK) {
            throw std::runtime_error(curl_easy_strerror(code));
        }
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
    bool verify_tls_;
};

static std::string required_env(const char *name) {
    const auto *value = std::getenv(name);
    if (!value || !*value) throw std::invalid_argument(std::string("Set ") + name);
    return value;
}

int main(int argc, char **argv) {
    if (argc != 4) {
        std::cerr << "usage: driver POOL HTTP_MONITOR SECRET\n";
        return 1;
    }
    const std::string pool = argv[1], monitor = argv[2];
    curl_global_init(CURL_GLOBAL_DEFAULT);
    try {
        const auto host = required_env("BIGIP_HOST");
        const auto *port = std::getenv("BIGIP_REST_PORT");
        const auto *insecure = std::getenv("BIGIP_REST_TEST_INSECURE");
        const bool test = host == "127.0.0.1" && insecure && std::string_view(insecure) == "1";
        const auto driver = std::make_shared<CurlDriver>("https://" + host + ":" + (port ? port : "443"),
            required_env("BIGIP_USERNAME"), required_env("BIGIP_PASSWORD"), !test);

        const auto members = bigip::ReadSession(driver).pool_members(pool);
        if (members.state != bigip::ReadState::present) throw std::runtime_error("Cannot read the pool");
        std::cout << pool << " has " << members.entries.size() << " members\n";

        // The secret checkout-probe is in SHOP_CHECKOUT_PROBE.
        const bigip::Writer writer(driver, bigip::EnvSecretResolver("SHOP_"));
        const auto state = writer.write_secret("ltm monitor http", monitor, "password", bigip::SecretToken{argv[3]});
        std::cout << "password of ltm monitor http " << monitor << ": "
                  << (state == bigip::SecretState::encrypted ? "encrypted" : "not_shown") << '\n';
    } catch (const bigip::SecretError &error) {
        std::cerr << bigip::reason_name(error.reason()) << ": " << error.what() << '\n';
        return 1;
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
