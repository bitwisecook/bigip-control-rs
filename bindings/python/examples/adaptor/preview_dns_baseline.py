# SPDX-License-Identifier: MIT

"""Preview a management DNS change on a local tmsh exchange."""

import json

from bigip_control import Adaptor, Connection, TmshDriver
from bigip_control.driver.rest import Response
from bigip_control.transport import Exchange, Request


# This carrier gives the DNS settings as tmsh prints them. It accepts only the commands that it
# knows.
class DnsReports(Exchange):
    verifies_tls = True

    def __init__(self) -> None:
        self.commands: list[str] = []

    def send(self, request: Request) -> Response:
        assert (request.method, request.target) == ("POST", "/mgmt/tm/util/bash")
        arguments = json.loads(request.content)["utilCmdArgs"]
        # Read the tmsh command in the transport envelope. The fixture never runs it.
        command = arguments.split("tmsh -q -c '", 1)[1].split("'", 1)[0]
        reports = {
            "list /sys dns all-properties": "sys dns {\n name-servers none\n search { old.example }\n}\n",
            "show sys version": "Sys::Version\nMain Package\n Product BIG-IP\n Version 21.1.0.4\n Build 0.0.3\n",
        }
        assert command in reports, command
        self.commands.append(command)
        body = {"kind": "tm:util:bash:runstate", "commandResult": reports[command] + "\n__bigip_shell_status=0\n"}
        return Response(200, (), json.dumps(body).encode())


def preview_dns() -> None:
    reports = DnsReports()
    connection = Connection.shell_over_rest(Connection.exchange(reports))
    with Adaptor.open({"edge": TmshDriver(connection)}) as adaptor:
        device = adaptor.device("edge")
        # Read the present settings of the management DNS.
        before = device.network_settings("dns")
        assert before["search"] == ["old.example"]
        assert before["name_servers"] == []
        print(f"Current DNS search list: {before['search']}")

        request_id = "fixture-dns-preview"
        # Ask for an empty search list. The other fields of the DNS settings stay as they are.
        tx = device.network_baseline({"service": "dns", "search": []}, request_id=request_id)
        assert tx.request_id == request_id and tx.run is None
        assert reports.commands == ["list /sys dns all-properties"]
        tx.load()
        reads_at_preview = len(reports.commands)
        # The preview sends nothing. It uses the state that `load` read.
        plan = tx.preview()
        assert len(reports.commands) == reads_at_preview
        fields = plan.as_dict()
        assert plan.is_ready() and not fields["blockers"]
        # The change has one step, and the footprint tells which setting it owns.
        unit, = fields["units"]
        assert unit["footprint"] == ["device.management.dns.search"]
        assert unit["steps"] == [{"tmsh": "modify /sys dns search none"}]
        # The library cannot take this change back by itself, and the preview tells this.
        warning, = fields["irreversible"]
        assert warning["code"] == "bigip.preview.irreversible"
        print(f"Proposed DNS search list: []; scope {unit['footprint'][0]}")
        print(f"Warning: {warning['reason']}")
        assert tx.run is None

    assert reports.commands == ["list /sys dns all-properties", "list /sys dns all-properties", "show sys version"]
    print(f"Request {request_id}: {len(reports.commands)} fixture reads; no admitted run")


if __name__ == "__main__":
    preview_dns()
