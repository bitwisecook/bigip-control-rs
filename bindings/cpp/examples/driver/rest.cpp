// SPDX-License-Identifier: MIT

// Read virtual servers with the three REST methods that change nothing: GET, HEAD and OPTIONS.
//
// Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD.
//
//   ./rest /Common/checkout

#include "../connect.hpp"

// Shows the status, the headers and the body of a reply.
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

        // Open the driver. The library asks the providers for the password at each login.
        const auto driver = open_rest();
        const auto providers = open_providers();
        const bigip::RequestOptions options{&providers};

        // The library puts the full path of the object in the place of {resource-id}.
        const auto key = argc > 1 ? argv[1] : "/Common/checkout";
        const std::string_view list = "/mgmt/tm/ltm/virtual";
        const std::string_view item = "/mgmt/tm/ltm/virtual/{resource-id}";

        // GET gives the objects. $select limits the properties, and $top limits the number of objects.
        print("GET", driver.inspect(RestMethod::get, list,
            {}, {{"$select", "name,partition,destination,pool"}, {"$top", "10"}}, options));
        const std::vector<std::string> parameters{key};
        print("GET", driver.inspect(RestMethod::get, item, parameters, {}, options));

        // HEAD gives only the headers. OPTIONS gives the description of the route.
        print("HEAD", driver.inspect(RestMethod::head, list, {}, {}, options));
        print("HEAD", driver.inspect(RestMethod::head, item, {key}, {}, options));
        print("OPTIONS", driver.inspect(RestMethod::options, list, {}, {}, options));
        print("OPTIONS", driver.inspect(RestMethod::options, item, {key}, {}, options));
    });
}
