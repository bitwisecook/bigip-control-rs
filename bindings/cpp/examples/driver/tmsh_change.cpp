// SPDX-License-Identifier: MIT

// Read the description of a pool with tmsh, change it, and read it again.
//
// The program changes the running configuration of the device, and does not save it. Set BIGIP_HOST,
// BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS. To use iControl REST in place of SSH, set
// BIGIP_TMSH_TRANSPORT=rest.
//
//   ./tmsh_change /Common/web "Web service"

#include "../connect.hpp"

// Shows the description of the pool, if it has one.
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

        // Open tmsh on the device.
        const auto driver = open_tmsh(setting("BIGIP_TMSH_TRANSPORT", "ssh"));
        const auto providers = open_providers();

        // Make the two commands. The library puts quotes around a text where tmsh needs them.
        const auto query = bigip::TmshQuery::list("ltm pool").named(pool);
        const auto change = bigip::TmshCommand(bigip::TmshVerb::modify, "ltm pool")
                                .named(pool).argument("description").argument(description);

        try {
            // Show the description before the change.
            show(pool, driver.read(query, {&providers}));
            const auto writer = driver.writer({&providers});

            // Validate the change first. The device finds the errors, and changes nothing.
            writer.transaction({change}, bigip::TmshMode::validate);

            // Change the pool, and show the new description.
            writer.run(change);
            show(pool, driver.read(query, {&providers}));
        } catch (const bigip::error &error) {
            // The delivery tells how far the change came, for example "not-sent".
            throw std::runtime_error(error.delivery() + ": " + error.message());
        }
    });
}
