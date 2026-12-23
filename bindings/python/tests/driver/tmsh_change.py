# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Send the requests of bindings/tests/test_tmsh_change.py, in their order."""

import json
import os

from bigip_control import ArchiveDriver, BigipError, Connection, Providers, TmshDriver
from bigip_control.transport import Request, Exchange
from bigip_control.driver.rest import Response
from bigip_control.secret import SecretError, SecretReason, SecretToken
from bigip_control.driver.tmsh import Action, ChangeError, Command, Delivery, Mode, Output, Query, Verb, Writer, read


def fails(kind, call, *args):
    try:
        call(*args)
    except kind as error:
        assert "hunter2" not in f"{error} {error!r}"
        return error
    raise AssertionError(f"expected {kind}")


def refused(delivery, text, call, *args):
    error = fails(ChangeError, call, *args)
    assert error.delivery is delivery and text in str(error), repr(error)
    return error


def check_pool(output: Output) -> None:
    assert output.entries is not None
    (entry,) = output.entries
    assert (entry.header, entry.name) == ("ltm pool web", "/Common/web")
    assert entry.settings == (("load-balancing-mode", "round-robin"), ("members", "none"))
    assert output.warnings == ("ltm/pool is deprecated",) and output.options == ("all-properties",)


def check_reads(read, writer: Writer) -> None:
    pool = Query("ltm pool", "/Common/web")
    check_pool(read(pool))
    read(Query("ltm pool", action=Action.SHOW, pattern="/Common/w*", arguments=["members"]))
    read(Query("ltm pool", folder="/Common", without_defaults=True))
    help_page = read(Query("ltm pool", action=Action.HELP))
    assert help_page.entries is None and help_page.text == "done"
    assert "01020036:3" in str(fails(BigipError, read, Query("sys nothing", "a")))
    fails(BigipError, read, Query("ltm pool", "all"))
    check_pool(writer.read(pool))


def check_changes(writer: Writer) -> None:
    others = (Verb.REBOOT, Verb.SHUTDOWN, Verb.SAVE_TO_FILE)
    for verb in Verb:
        if verb not in others:
            assert writer.run(Command(verb, "ltm pool", "a")) == "done"
    writer.run(Command(Verb.REBOOT))
    writer.run(Command(Verb.SHUTDOWN))
    writer.run(Command.to_file(Query("sys connection", action=Action.SHOW), "connections"))
    writer.run(Command(Verb.DELETE, "ltm pool", pattern="/Common/w*"))
    members = Command(Verb.MODIFY, "ltm pool", "/Common/web",
                      arguments=["members", "add", ["192.0.2.1:80", ["description", "two words"]]])
    writer.run(members)
    writer.transaction([members], Mode.VALIDATE)
    writer.transaction([members], Mode.APPLY)
    stanza = "ltm data-group internal /Common/a {\n    type string\n}\n"
    writer.merge(stanza, Mode.APPLY)
    writer.merge(stanza, Mode.VALIDATE)
    assert not writer.edit("ltm pool", "/Common/web", Mode.APPLY, str)
    assert writer.edit("ltm pool", "/Common/web", Mode.APPLY, lambda text: text + "# edited\n")


def check_failures(writer: Writer, driver: TmshDriver, providers: Providers) -> None:
    refused(Delivery.ANSWERED, "01020036:3", writer.run, Command(Verb.SAVE, "sys config"))
    refused(Delivery.MAYBE_DELIVERED, "not known", writer.run, Command(Verb.RUN, "util ping"))
    refused(Delivery.NOT_SENT, "more than one object", writer.run, Command(Verb.DELETE, "ltm pool", "all"))
    refused(Delivery.NOT_SENT, "no commands", writer.transaction, [], Mode.APPLY)
    refused(Delivery.NOT_SENT, "only create, modify and delete", writer.transaction, [Command(Verb.REBOOT)], Mode.APPLY)
    password = Command(Verb.MODIFY, "ltm monitor http", "p", arguments=["password", SecretToken("probe")])
    assert fails(SecretError, writer.run, password).reason is SecretReason.NO_RESOLVER
    with_secrets = Writer(driver, providers=providers, secrets=lambda lookup: "sentinel-hunter2")
    refused(Delivery.NOT_SENT, "Use SSH", with_secrets.run, password)
    for call in (lambda: Query("ltm pool", arguments="members"), lambda: Writer(ArchiveDriver(Connection.file("bigip.conf"))),
                 lambda: read(ArchiveDriver(Connection.file("bigip.conf")), Query("ltm pool"))):
        fails(TypeError, call)


class Device(Exchange):
    """A device in memory. It is offline after one change."""

    offline = False

    def send(self, request: Request) -> Response:
        answers = {
            "/mgmt/tm/sys/version": {"entries": {"version": {"nestedStats": {"entries": {
                "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"}}}}}},
            "/mgmt/tm/cm/device": {"items": [{"selfDevice": True, "machineId": "lab"}]},
            "/mgmt/tm/util/bash": {"kind": "tm:util:bash:runstate", "command": "run",
                                   "commandResult": "done\n__bigip_shell_status=0\n"},
        }
        if request.method == "POST" and self.offline:
            raise OSError("sentinel-hunter2")
        return Response(200, (("Content-Type", "application/json"),), json.dumps(answers[request.target]).encode())


def check_driver() -> None:
    device = Device()
    driver = TmshDriver(Connection.shell_over_rest(Connection.exchange(device)))
    writer = Writer(driver)
    assert writer.run(Command(Verb.SAVE, "sys config")) == "done"
    assert read(driver, Query("ltm", action=Action.HELP)).text == "done"
    device.offline = True
    error = refused(Delivery.MAYBE_DELIVERED, "OSError", writer.run, Command(Verb.REBOOT))
    assert isinstance(error.__cause__, OSError)
    assert isinstance(fails(BigipError, writer.read, Query("ltm pool")).__cause__, OSError)


def main() -> None:
    check_driver()
    authority = f'127.0.0.1:{os.environ["BIGIP_REST_PORT"]}'
    https = Connection.https(authority, "reader", verify_tls=False)
    driver = TmshDriver(Connection.shell_over_rest(https))
    providers = Providers(credentials=lambda authority, user: "fixture")
    writer = Writer(driver, providers=providers, limit=90)
    check_reads(writer.read, writer)
    check_changes(writer)
    check_failures(writer, driver, providers)


if __name__ == "__main__":
    main()
