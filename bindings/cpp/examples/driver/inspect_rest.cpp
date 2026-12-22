// SPDX-License-Identifier: MIT

#include "../connect.hpp"

#include <map>

static bigip::RestMethod inspection_method(std::string_view method) {
    if (method == "GET") return bigip::RestMethod::get;
    if (method == "HEAD") return bigip::RestMethod::head;
    if (method == "OPTIONS") return bigip::RestMethod::options;
    throw std::invalid_argument("Unsupported REST inspection method");
}

int main(int argc, char **argv) {
    return run_example([&] {
        if (argc < 3) {
            throw std::invalid_argument("usage: cpp_inspect_rest GET|HEAD|OPTIONS TEMPLATE [KEY ...] [-- NAME=VALUE ...]");
        }
        const auto method = inspection_method(argv[1]);
        std::vector<std::string_view> keys;
        std::map<std::string_view, std::string_view> query;
        int index = 3;
        for (; index < argc && std::string_view(argv[index]) != "--"; ++index) keys.emplace_back(argv[index]);
        for (++index; index < argc; ++index) {
            const std::string_view argument(argv[index]);
            const auto equals = argument.find('=');
            if (equals == 0 || equals == std::string_view::npos ||
                !query.emplace(argument.substr(0, equals), argument.substr(equals + 1)).second) {
                throw std::invalid_argument("Supply each query argument once as NAME=VALUE");
            }
        }
        const auto providers = open_providers();
        const auto reply = open_rest().inspect(method, argv[2], keys, query, {&providers});
        std::cout << "HTTP " << reply.status() << '\n';
        for (const auto &[name, value] : reply.headers()) std::cout << name << ": " << value << '\n';
        std::cout << '\n';
        const auto body = reply.body();
        if (!body.empty()) {
            std::cout.write(reinterpret_cast<const char *>(body.data()), static_cast<std::streamsize>(body.size()));
        }
        if (!std::cout) throw std::runtime_error("Cannot write the body");
    });
}
