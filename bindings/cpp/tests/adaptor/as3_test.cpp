// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#undef NDEBUG
#include <cassert>
#include <fstream>
#include <iostream>
#include <iterator>
#include <map>

static std::string text_of(const std::string &path) {
    std::ifstream file(path, std::ios::binary);
    assert(file);
    return {std::istreambuf_iterator<char>(file), {}};
}

// Answers from the lines of replies.tsv: the method, the path, the status and the body.
class Replies : public bigip::Exchange {
  public:
    explicit Replies(const std::string &path) {
        std::ifstream file(path);
        for (std::string method, target, status, body; std::getline(file, method, '\t') &&
             std::getline(file, target, '\t') && std::getline(file, status, '\t') && std::getline(file, body);) {
            replies_[method + " " + target] = {std::stoi(status), body};
        }
    }
    bigip::RestAnswer send(const bigip::RestMessage &request) override {
        const std::string target(request.target);
        const auto &[status, body] = replies_.at(std::string(request.method) + " " + target.substr(0, target.find('?')));
        return {static_cast<std::uint16_t>(status), {{"Content-Type", "application/json"}}, body};
    }

  private:
    std::map<std::string, std::pair<int, std::string>> replies_;
};

template <typename Action>
static std::string code_of(Action action) {
    try {
        action();
    } catch (const bigip::error &error) {
        assert(error.message().find("hidden") == std::string::npos);
        return error.code_text();
    }
    return "";
}

static void check(bigip::Transaction change, const std::string &operation) {
    assert(change.tenant_reviews().empty());
    change.compare();
    const auto reviews = change.tenant_reviews();
    assert(reviews.size() == 1);
    const auto &review = reviews[0];
    assert(review.tenant == "Shop" && review.version == "3.56.0-10" && !review.lock_key && review.drift.empty());
    const auto &made = review.changes.at(0);
    assert(made.effect == bigip::TenantEffect::create && made.kind == "ltm/pool" && made.path == "/Shop/A1/web");
    assert(made.properties.empty() && !made.only_secrets && made.key().name() == "/Shop/A1/web");
    try {
        change.qualify();
        assert(false);
    } catch (const bigip::unsupported_error &error) {
        assert(error.code_text() == std::string("bigip.qualify.capability"));
        assert(error.message().find(operation) != std::string::npos);
    }
}

int main(int argc, char **argv) {
    assert(argc == 2);
    const std::string folder = std::string(argv[1]) + "/";
    bigip::Drivers drivers;
    drivers.add("edge", bigip::Driver::rest(bigip::transport::Connection::exchange(
                            std::make_shared<Replies>(folder + "replies.tsv"))));
    const auto device = bigip::Adaptor::open(drivers).device("edge");
    const auto declaration = text_of(folder + "declaration.json");

    check(device.as3_workload(declaration, "Shop", "payments"), "deploy@3.56.0-10");
    const auto application = device.fast_render(text_of(folder + "render.json"));
    assert(application.template_name() == "own/pool" && application.tenant() == "Shop" && application.name() == "A1");
    assert(application.declaration().find("\"web\"") != std::string_view::npos);
    check(device.fast_workload(application, "payments"), "deploy-application@3.56.0-10");

    assert(code_of([&] { device.as3_workload("{\"a\": hidden}", "Shop", "payments"); }) == "bigip.c.argument");
    assert(code_of([&] { device.as3_retirement("Common", "payments"); }) == "bigip.preview.path");
    assert(code_of([&] { device.fast_retirement("Shop", "a/b", "payments"); }) == "bigip.preview.path");
    assert(code_of([&] { device.fast_render("{\"name\": \"own\"}"); }) == "bigip.fast.invalid");
    assert(device.as3_retirement("Shop", "payments", "retire").request_id() == "retire");
    assert(!device.fast_retirement("Shop", "A1", "payments").request_id().empty());

    // A device of a later version can give a word that this version does not know.
    const bigip::model::Word<bigip::TemporaryFileReason> later(std::string_view("later"));
    assert(!later.known() && later.text() == "later");
    std::cout << "as3: ok\n";
}
