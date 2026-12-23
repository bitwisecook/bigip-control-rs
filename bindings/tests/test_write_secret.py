# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Only the driver of a language gets the value of a secret, and the device must encrypt it."""

from functools import partial
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from test_driver import DriverHandler, PATH, VALUE as QUOTED, reported
from test_rest_fixture import serve_https

VALUE = "sentinel 'hunter2' é"


def run(command, mode, *, variable=None, file=None, secret="checkout-probe"):
    """Return the result of the program and the changes that the device got."""
    requests = []
    handler = partial(DriverHandler, mode, requests, transaction={}, user_agent=None)
    with tempfile.TemporaryDirectory() as folder, serve_https(handler, with_cert=True) as (port, cert):
        if file is not None:
            Path(folder, secret).write_text(file, encoding="utf-8")
        env = dict(os.environ, BIGIP_HOST="127.0.0.1", BIGIP_USERNAME="reader", BIGIP_PASSWORD="fixture",
                   SECRETS_DIRECTORY=folder)
        env.update(BIGIP_CA_FILE=str(cert), NODE_EXTRA_CA_CERTS=str(cert), BIGIP_JOURNAL=str(Path(folder, "journal")))
        env.pop("BIGIP_REST_TEST_INSECURE", None)
        env["BIGIP_REST_PORT"] = str(port)
        env.pop("SHOP_CHECKOUT_PROBE", None)
        if variable is not None:
            env["SHOP_CHECKOUT_PROBE"] = variable
        result = subprocess.run([*command, "ltm monitor http", "/Common/probe", "password", secret],
                                env=env, capture_output=True, encoding="utf-8", timeout=120, check=False)
    for text in (result.stdout, result.stderr):
        assert "sentinel" not in text and "hunter2" not in text, f"{mode}: the program printed a secret"
    return result, requests


def main():
    separator = sys.argv.index("--")
    command = sys.argv[separator + 1:]
    change = [(PATH, "application/json", {"password": VALUE})]
    success = "password of ltm monitor http /Common/probe: committed\n"
    for places in ({"variable": VALUE}, {"file": VALUE}, {"variable": VALUE, "file": "sentinel other"}):
        result, requests = run(command, "encrypts", **places)
        assert (result.returncode, result.stdout) == (0, success), result
        assert requests == change, requests
    for mode, places, codes, sent in (
        ("encrypts", {}, ("bigip.secret.not-found",), []),
        ("encrypts", {"variable": "", "file": VALUE}, ("bigip.secret.invalid-value",), []),
        ("encrypts", {"variable": f"$M$ab${VALUE}"}, ("bigip.secret.invalid-value",), []),
        # BIG-IP adds a backslash to a quote and to a backslash in this field.
        ("encrypts", {"variable": QUOTED}, ("bigip.secret.invalid-value",), []),
        ("refused", {"variable": VALUE}, ("bigip.rest.400",), change),
        ("clear", {"variable": VALUE}, ("bigip.secret.not-encrypted",), change),
        ("lost", {"variable": VALUE}, ("bigip.driver.failed", "bigip.driver.raised"), change),
    ):
        result, requests = run(command, mode, **places)
        assert result.returncode != 0 and not result.stdout, result
        assert reported(result.stderr).startswith(tuple(f"{code}: " for code in codes)), result.stderr
        assert requests == sent, requests
    print("The checked transaction verified the secret field and refused unconfirmed writes without exposing values")


if __name__ == "__main__":
    main()
