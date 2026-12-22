// SPDX-License-Identifier: MIT

// Reads the description of a pool through tmsh, and changes it.

#include "../connect.hpp"

static void show(const std::string &pool, const bigip::TmshOutput &output) {
    for (const auto &entry : output.entries.value()) {
        for (const auto &[name, value] : entry.settings) {
            if (name == "description") std::cout << pool << " has description " << value << '\n';
        }
    }
}

int main(int argc, char **argv) {
    return run_example([&] {
        if (argc != 3) throw std::invalid_argument("usage: tmsh_change POOL DESCRIPTION");
        const std::string pool = argv[1], description = argv[2];
        const auto driver = open_tmsh(setting("BIGIP_TMSH_TRANSPORT", "ssh"));
        const auto providers = open_providers();
        const auto query = bigip::TmshQuery::list("ltm pool").named(pool);
        const auto change = bigip::TmshCommand(bigip::TmshVerb::modify, "ltm pool")
                                .named(pool).argument("description").argument(description);
        try {
            show(pool, driver.read(query, {&providers}));
            const auto writer = driver.writer({&providers});
            // The device finds the errors, and changes nothing.
            writer.transaction({change}, bigip::TmshMode::validate);
            writer.run(change);
            show(pool, driver.read(query, {&providers}));
        } catch (const bigip::error &error) {
            // The delivery tells how far the change came.
            throw std::runtime_error(error.delivery() + ": " + error.message());
        }
    });
}
