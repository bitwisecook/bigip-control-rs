# SPDX-License-Identifier: MIT

"""Read the REST catalogue fixture through the installed Python adaptor."""

from os import environ
import sys

from bigip_control.adaptor import Adaptor
from bigip_control.transport import IControlRest


def main():
    rest = Adaptor(driver=IControlRest(
        "127.0.0.1", "reader", "fixture", port=int(environ["BIGIP_REST_FIXTURE_PORT"]), verify_tls=False,
    )).rest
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
