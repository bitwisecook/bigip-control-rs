// SPDX-License-Identifier: MIT

// Load, preview, commit and revert one pool-member change on an in-memory fixture.

#include "cpp/bigip.hpp"

#include <iostream>
#include <stdexcept>
#include <string>

static void check(bool accepted, const char *label) {
    if (!accepted) throw std::runtime_error(label);
}

int main() {
    try {
        const std::string pool_name = "/P/checkout";
        const std::string first = "/P/web1:8443";
        const std::string second = "/P/web2:8443";
        // [open-adaptor]
        const auto fixture = bigip::FixtureDevice::pool(pool_name, {{first, 2}, {second, 1}});
        bigip::Drivers drivers;
        drivers.add("east-a", bigip::Driver::rest(bigip::transport::Connection::fixture(fixture)));
        const bigip::Adaptor adaptor = bigip::Adaptor::open(drivers);
        const auto selected = adaptor.device("east-a");
        // [open-adaptor]
        const auto pool = selected.key("ltm/pool", pool_name);

        bigip::Transaction tx = selected.transaction("checkout-member-ratio");
        tx.set(pool, {"members", first, "ratio"}, bigip::Value(5));
        // [preview-transaction]
        tx.load();
        const bigip::Preview preview = tx.preview();
        check(preview.ready() && preview.changes().size() == 1, "one ready change");
        // [preview-transaction]
        check(fixture.ratio(pool_name, first) == 2 && !tx.run(), "no admission or effect from preview");
        std::cout << "preview: ratio 2 -> 5\n";

        const auto outcome = tx.commit();
        check(outcome.committed() && fixture.ratio(pool_name, first) == 5, "committed ratio");
        const auto recorded = adaptor.run(outcome.run().id()).status();
        check(recorded.state == "committed", "committed run");
        std::cout << "commit: ratio 5, run committed\n";

        const auto inverse = outcome.revert();
        check(inverse.committed() && fixture.ratio(pool_name, first) == 2 &&
              fixture.ratio(pool_name, second) == 1, "restored ratio and unchanged neighbour");
        std::cout << "revert: ratio 2, neighbour ratio 1\n";
    } catch (const bigip::error &problem) {
        std::cerr << problem.code_text() << '\n';
        return 1;
    } catch (const std::runtime_error &problem) {
        std::cerr << problem.what() << '\n';
        return 1;
    }
}
