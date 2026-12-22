// SPDX-License-Identifier: MIT

#include "../connect.hpp"

static void print(std::string_view method, const bigip::RestResponse &reply) {
    const auto body = reply.body();
    std::cout << method << ' ' << reply.status() << ' ' << body.size() << '\n';
    for (const auto &[name, value] : reply.headers()) std::cout << name << ": " << value << '\n';
    if (!body.empty()) {
        std::cout.write(reinterpret_cast<const char *>(body.data()), static_cast<std::streamsize>(body.size()));
        std::cout << '\n';
    }
}

int main(int argc, char **argv) {
    return run_example([&] {
        using bigip::RestMethod;
        const auto driver = open_rest();
        const auto providers = open_providers();
        const bigip::RequestOptions options{&providers};
        const auto key = argc > 1 ? argv[1] : "/Common/checkout";
        const std::string_view list = "/mgmt/tm/ltm/virtual";
        const std::string_view item = "/mgmt/tm/ltm/virtual/{resource-id}";
        print("GET", driver.inspect(RestMethod::get, list,
            {}, {{"$select", "name,partition,destination,pool"}, {"$top", "10"}}, options));
        const std::vector<std::string> parameters{key};
        print("GET", driver.inspect(RestMethod::get, item, parameters, {}, options));
        print("HEAD", driver.inspect(RestMethod::head, list, {}, {}, options));
        print("HEAD", driver.inspect(RestMethod::head, item, {key}, {}, options));
        print("OPTIONS", driver.inspect(RestMethod::options, list, {}, {}, options));
        print("OPTIONS", driver.inspect(RestMethod::options, item, {key}, {}, options));
    });
}
