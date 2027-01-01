// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include <cpp/bigip.hpp>

#undef NDEBUG
#include <cassert>
#include <stdexcept>
#include <thread>

int main() {
    using namespace bigip;
    const auto fixture = FixtureDevice::pool("/P/pool", {{"/P/m:443", 1}});
    Drivers drivers;
    for (const auto *authority : {"east", "west"})
        drivers.add(authority, Driver::rest(transport::Connection::fixture(fixture)));
    const auto estate = Estate::open(Adaptor::open(drivers));
    const auto member = Key("ltm/pool", "/P/pool").part("ltm/pool/members", "/P/m:443");
    const WorkloadId checkout{"registry", "checkout"};
    const AssociationObject west{"west", member};
    const auto caller = std::this_thread::get_id();
    const AssociationResolver resolver = [&](const AssociationLookup &lookup, const AssociationProgress &progress) {
        assert(progress.active() && std::this_thread::get_id() == caller);
        std::vector<WorkloadAssociation> rows;
        if (const auto *workload = std::get_if<WorkloadId>(&lookup)) {
            assert(workload->provider == checkout.provider && workload->name == checkout.name);
            rows = {{checkout, {"east", member}, std::nullopt}, {checkout, west, "candidate"}};
        } else {
            const auto &object = std::get<AssociationObject>(lookup);
            assert(object.authority == west.authority && object.key.parent()->name() == "/P/pool");
            rows = {{checkout, object, std::nullopt}, {{"registry", "billing"}, object, std::nullopt}};
        }
        return std::vector<AssociationSource>{{"registry", "rev-1", std::nullopt, std::move(rows)},
            {"labels", std::nullopt, "unreachable", {}}};
    };

    const auto report = estate.workload_associations(checkout, resolver);
    assert(std::get<WorkloadId>(report.lookup).name == checkout.name);
    const auto &sources = report.sources;
    assert(sources.size() == 2 && sources[0].source == "registry" && sources[0].revision == "rev-1");
    assert(!sources[0].partial_reason && sources[1].partial_reason == "unreachable");
    assert(!sources[1].revision && sources[1].associations.empty());
    assert(sources[0].associations.size() == 2 && !sources[0].associations[0].ambiguity);
    assert(sources[0].associations[1].ambiguity == "candidate");
    const auto &owned = sources[0].associations[1].object;
    assert(owned.authority == "west" && KeyView(owned.key) == KeyView(member));

    const auto reverse = estate.workload_associations(west, resolver);
    assert(KeyView(std::get<AssociationObject>(reverse.lookup).key) == KeyView(member));
    const auto &billing = reverse.sources[0].associations[1];
    assert(billing.workload.name == "billing" && !billing.ambiguity);

    const Call call;
    try {
        static_cast<void>(estate.workload_associations(checkout,
            [&](const auto &, const auto &progress) -> std::vector<AssociationSource> {
                call.cancel();
                assert(!progress.active());
                return {};
            }, call));
        assert(false);
    } catch (const cancelled_error &) {
        assert(call.cancelled());
    }
    try {
        static_cast<void>(estate.workload_associations(checkout,
            [](const auto &, const auto &) -> std::vector<AssociationSource> {
                throw std::runtime_error("registry unavailable");
            }));
        assert(false);
    } catch (const invalid_error &error) {
        try {
            std::rethrow_if_nested(error);
            assert(false);
        } catch (const std::runtime_error &cause) {
            assert(std::string(cause.what()) == "registry unavailable");
        }
    }
    assert(fixture.writes() == 0);
}
