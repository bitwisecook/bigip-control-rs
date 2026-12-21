# SPDX-License-Identifier: MIT

"""Read the REST catalogue fixture through the installed Python adaptor."""

from os import environ
import sys

from bigip_control import Connection, Providers, RestDriver
from bigip_control.adaptor import Adaptor


def main():
    authority = f'127.0.0.1:{environ["BIGIP_REST_FIXTURE_PORT"]}'
    driver = RestDriver(Connection.https(authority, "reader", verify_tls=False))
    providers = Providers(credentials=lambda authority, account: "fixture")
    rest = Adaptor(driver=driver, providers=providers).rest
    for line in sys.stdin:
        probe, method, template, *parameters = line.rstrip("\n").split("\t")
        route = rest[template]
        response = getattr(route, method.lower())(*parameters, query={
            "$select": "fullPath,generation", "name": "a & b", "probe": probe,
        })
        head = method == "HEAD"
        headers = [value for key, value in response.headers if key == "x-fixture"]
        if (response.status != (403 if head else 200) or headers != ["first", "second"]
                or response.content != (b"" if head else b" \x00\xff\n")):
            raise RuntimeError(f"{method} {template}: unexpected response {response!r}")
        print(probe)


if __name__ == "__main__":
    main()
