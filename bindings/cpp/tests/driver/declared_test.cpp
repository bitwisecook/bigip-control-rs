// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#undef NDEBUG
#include <cassert>

static bigip::Declaration shop(const std::string &description) {
    return {"/Common/shop", {{"tm:ltm:pool", R"({"name": "web", "description": ")" + description + "\"}"}}};
}

template <typename Make>
static std::string refusal(Make make) {
    try {
        make();
    } catch (const std::invalid_argument &error) {
        return error.what();
    }
    return {};
}

int main() {
    const bigip::DeclaredPlan plan(shop("before"), shop("after"));
    assert(plan.application() == "/Common/shop" && plan.action() == bigip::DeclaredAction::replace);
    assert(plan.changes().size() == 1 && plan.changes()[0].action == bigip::ResourceAction::update);
    assert(plan.changes()[0].properties == std::vector<std::string>{"description"});

    const auto created = bigip::DeclaredPlan(std::nullopt, shop("after"));
    assert(created.action() == bigip::DeclaredAction::create);
    // A copy and an inverse stay valid without the first plan.
    const auto removed = bigip::DeclaredPlan(created).inverse();
    assert(removed.action() == bigip::DeclaredAction::remove);
    assert(removed.changes()[0].action == bigip::ResourceAction::remove);
    assert(bigip::DeclaredPlan(shop("after"), shop("after")).action() == bigip::DeclaredAction::unchanged);

    assert(!refusal([] { bigip::DeclaredPlan(std::nullopt, std::nullopt); }).empty());
    auto other = shop("after");
    other.application = "/Common/other";
    assert(!refusal([&] { bigip::DeclaredPlan(shop("before"), other); }).empty());
    auto set = shop("after");
    set.settings = R"({"example": true})";
    assert(!refusal([&] { bigip::DeclaredPlan(shop("before"), set); }).empty());
    assert(bigip::DeclaredPlan(std::nullopt, set).action() == bigip::DeclaredAction::create);
    const bigip::Declaration metadata{"/Common/shop", {{"tm:ltm:pool", R"({"name": "web", "generation": 4})"}}};
    assert(refusal([&] { bigip::DeclaredPlan(std::nullopt, metadata); }).find("generation") != std::string::npos);
    auto loaded = shop("after");
    loaded.resources[0].settings = R"({"fromData": {"text": "a"}})";
    assert(bigip::DeclaredPlan(shop("after"), loaded).changes()[0].properties == std::vector<std::string>{"fromData"});
    loaded.resources[0].settings = R"({"kind": "other"})";
    assert(!refusal([&] { bigip::DeclaredPlan(std::nullopt, loaded); }).empty());
    const bigip::Declaration text{"/Common/shop", {{"tm:ltm:pool", "not JSON"}}};
    assert(!refusal([&] { bigip::DeclaredPlan(std::nullopt, text); }).empty());

    try {
        bigip::DeclaredPlan(std::nullopt, metadata);
        assert(false);
    } catch (const bigip::DeclarationError &error) {
        assert(error.reason() == bigip::DeclarationReason::read_only && error.fields().at("property") == "generation");
    }
    const bigip::Declaration empty{"/Common/shop", {}};
    assert(bigip::DeclaredPlan(shop("before"), empty).action() == bigip::DeclaredAction::replace);
    assert(!refusal([&] { bigip::DeclaredPlan(empty, std::nullopt).inverse(); }).empty());

    const auto applied = bigip::rehearse_declared(plan);
    assert(applied.action == bigip::DeclaredAction::replace && applied.comparison->is_confirmed());
    using bigip::DeclaredFault;
    using bigip::DeclaredOutcome;
    using bigip::Delivery;
    const auto fails = [&](const std::optional<bigip::Declaration> &current, DeclaredFault fault) {
        try {
            bigip::rehearse_declared(plan, current, fault);
        } catch (const bigip::DeclaredApplyError &error) {
            assert(error.detail().application == "/Common/shop");
            return error.detail();
        }
        throw std::logic_error("expected a failure");
    };
    const auto blocked = fails(other, DeclaredFault::none);
    assert(blocked.outcome == DeclaredOutcome::blocked && blocked.delivery == Delivery::not_sent);
    assert(blocked.blockers.at(0).reason == bigip::BlockerReason::absent);
    const auto refused = fails(std::nullopt, DeclaredFault::refuse);
    assert(refused.outcome == DeclaredOutcome::refused && refused.delivery == Delivery::answered);
    const auto lost = fails(std::nullopt, DeclaredFault::lose_response);
    assert(lost.outcome == DeclaredOutcome::uncertain && lost.delivery == Delivery::maybe_delivered);
    assert(lost.observed->resources.size() == 2);

    const std::string response = R"({"name": "/Common/shop", "partition": "Common", "resources": [
        {"kind": "tm:ltm:pool", "properties": {"fullPath": "/Common/shop/web", "description": "other"}}]})";
    const auto compared = bigip::compare_declared(shop("after"), response);
    assert(compared.application.resources.at(0).path == "/Common/shop/web");
    assert(compared.comparison.unconfirmed.at(0).doubt == bigip::Doubt::different);
    assert(!refusal([&] { bigip::compare_declared(other, response); }).empty());
}
