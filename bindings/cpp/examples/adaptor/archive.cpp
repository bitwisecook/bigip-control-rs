// SPDX-License-Identifier: MIT

// Reads a virtual server with its pool, monitors and iRules from an archive.

#include "../connect.hpp"
#include "cpp/bigip/model/gtm.hpp"
#include "cpp/bigip/model/ltm.hpp"

#include <algorithm>

namespace {
template <typename Type>
Type value(const bigip::Observation &object, std::string_view name) {
    const auto field = object.at(name);
    if (const auto *found = field.value.get_if<Type>(); found && field.state == bigip::FieldState::known) return *found;
    throw std::domain_error(std::string(name) + " is not known");
}

// The mode of a wide IP or a DNS pool, and the names of its pools or members.
void print_answers(const bigip::Observation &found, const std::string &mode) {
    std::cout << found.key().kind() << ' ' << mode;
    for (std::size_t i = 0; i < found.part_count(); ++i) std::cout << ' ' << found.part(i).key().name();
    std::cout << '\n';
}

void print(const bigip::Device &device, const std::string &folder) {
    namespace ltm = bigip::model::ltm;
    bigip::LoadOptions options;
    options.kind = ltm::Virtual::kind;
    options.follow = {"default-pool.monitor", "rules"};
    const auto view = device.load(options);
    const auto object = [&](std::string_view kind, std::string_view name) { return view.at(device.key(kind, name)); };

    const ltm::Virtual server(object(ltm::Virtual::kind, folder + "/checkout"));
    const ltm::Pool pool(object(ltm::Pool::kind, server.default_pool().value()));
    std::cout << server.destination().value().text << '\n' << pool.name() << '\n';
    const auto rules = server.rules().value();
    for (const auto &rule : rules) {
        std::cout << rule << '\n' << value<std::string>(object(ltm::Rule::kind, rule), "code") << '\n';
    }
    for (const auto &[name, member] : pool.members()) std::cout << name << ' ' << member.node().value() << '\n';

    const auto policy = bigip::parse_monitor_policy(pool.monitor().value());
    std::cout << mode_text(policy.mode) << '\n';
    const std::string prefix = "ltm/monitor/";
    for (const auto &found : view) {
        // A monitor name does not tell its kind.
        const auto kind = found.key().kind();
        if (kind.substr(0, prefix.size()) != prefix ||
            std::find(policy.monitors.begin(), policy.monitors.end(), found.key().name()) == policy.monitors.end()) {
            continue;
        }
        std::cout << kind.substr(prefix.size()) << ' ' << value<std::int64_t>(found, "interval") << ' '
                  << value<std::int64_t>(found, "timeout") << '\n';
    }

    namespace gtm = bigip::model::gtm;
    const auto key = device.key(gtm::WideipA::kind, folder + "/checkout.example.test");
    const auto wide_ips = device.load(key);
    const auto wide_ip = wide_ips.at(key);
    print_answers(wide_ip, gtm::WideipA(wide_ip).pool_lb_mode().value());
    bigip::LoadOptions pools;
    pools.kind = gtm::PoolA::kind;
    const auto dns = device.load(pools);
    for (const auto &found : dns) {
        if (found.key().kind() != gtm::PoolA::kind) continue; // a load gives other kinds too
        print_answers(found, gtm::PoolA(found).load_balancing_mode().value());
    }

    // A QKView can leave data out. Then the field is unread, and Virtual::rules() throws.
    const auto omitted = object(ltm::Virtual::kind, folder + "/without-rules").field("rules");
    const bool unset = omitted && omitted->state == bigip::FieldState::unset;
    std::cout << (unset ? "no rules\n" : "rules are unread\n");
}
}

int main(int argc, char **argv) {
    return run_example([&] {
        if (argc != 3 && argc != 4) throw std::invalid_argument("usage: archive scf|ucs|qkview PATH [FOLDER]");
        bigip::ArchiveOptions options;
        options.format = argv[1];
        print(open_device(bigip::Driver::archive(bigip::transport::Connection::file(argv[2]), options)),
              argc == 4 ? argv[3] : "/Tenant/App");
    });
}
