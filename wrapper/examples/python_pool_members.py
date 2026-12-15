# SPDX-License-Identifier: MIT

from os import environ
import sys

from f5orchestrator.adaptor import Adaptor
from f5orchestrator.drivers import IControlRest

path, = sys.argv[1:]
host = environ["BIGIP_HOST"]
driver = IControlRest(
    host, environ["BIGIP_USERNAME"], environ["BIGIP_PASSWORD"],
    port=int(environ.get("BIGIP_REST_PORT", "443")),
    verify_tls=not (host == "127.0.0.1" and environ.get("BIGIP_REST_TEST_INSECURE") == "1"),
)
pool = Adaptor(driver=driver).pool(path)
for member in pool.named_members:
    endpoint = member.endpoint
    if endpoint is None:
        print(member.name, "-")
    else:
        scope = endpoint.route_domain if endpoint.route_domain is not None else "-"
        port = endpoint.port if endpoint.port is not None else "-"
        print(member.name, endpoint.address, scope, port)
