# SPDX-License-Identifier: MIT

"""Join local statistics replies and read the state of a fixture workload."""

import argparse
import json
from bigip_control import (
    Adaptor, Connection, ObjectStatus, RefusedStatistic, RestDriver, StatisticSample, Statistics,
    UnjoinedStatisticRow,
)
from bigip_control.driver.rest import Response
from bigip_control.transport import Exchange, Request

KIND = 'ltm/virtual'
NAME = '/P/service'
PACKETS_IN = f'{KIND}#clientside.pkts-in'
PACKETS_OUT = f'{KIND}#clientside.pkts-out'


def row(**entries: dict[str, int | str]) -> dict[str, object]:
    return {'nestedStats': {'entries': entries}}


# This carrier gives saved replies of iControl REST. One counter is larger than 2 to the power of
# 53, and one is not a number.
class CapturedReplies(Exchange):
    replies = {
        '/mgmt/tm/ltm/virtual/stats': {'entries': {
            'present': row(**{'tmName': {'description': NAME}, 'clientside.pktsIn': {'value': 9_007_199_254_740_993},
                              'clientside.pktsOut': {'description': 'bad'}}),
            'absent': row(tmName={'description': '/P/unseen'}),
        }},
        '/mgmt/tm/ltm/virtual/~P~service': {'fullPath': NAME, 'generation': 9, 'description': 'configuration'},
        '/mgmt/tm/ltm/pool/~P~web': {'fullPath': '/P/web', 'generation': 7, 'membersReference': {'items': [
            {'name': 'node:80', 'fullPath': '/P/node:80', 'address': '192.0.2.1', 'generation': 7},
        ]}},
        '/mgmt/tm/ltm/pool/stats': {'entries': {'web': row(**{
            'tmName': {'description': '/P/web'}, 'status.availabilityState': {'description': 'available'},
            'status.enabledState': {'description': 'disabled'}, 'status.statusReason': {'description': 'The pool is available'},
        })}},
        '/mgmt/tm/sys/folder/~P': {'fullPath': '/P'},
    }

    def send(self, request: Request) -> Response:
        assert request.method == 'GET'
        reply = self.replies.get(request.target.partition('?')[0])
        return Response(200 if reply else 404, (), json.dumps(reply or {'code': 404}).encode())


def check_statistics() -> None:
    with Adaptor.open({'edge-a': RestDriver(Connection.exchange(CapturedReplies()))}) as adaptor:
        device = adaptor.device('edge-a')
        key = device.key(KIND, NAME)
        # Load the object first. The statistics then belong to an object of this view.
        view = device.load(keys=[key])
        statistics: Statistics = device.statistics(view, KIND)
        assert statistics.view.same_facts(view)
        sample: StatisticSample
        # The sample has the exact counter. REST gives no time of its own, so the time is empty.
        sample, = statistics.samples(key)
        assert sample.object == key and sample.values[PACKETS_IN] == 9_007_199_254_740_993 and PACKETS_OUT not in sample.values
        assert sample.source == 'rest' and sample.epoch is None and sample.time_unix_ns is None
        unjoined: UnjoinedStatisticRow
        # This row names an object that the view does not have. The library shows it and does not
        # drop it.
        unjoined, = statistics.unjoined
        assert unjoined.keys == {'tmName': '/P/unseen'} and unjoined.matches == []
        refused: RefusedStatistic
        # This value is not a number. The library keeps its text and does not use zero.
        refused, = statistics.refused
        assert refused.statistic == PACKETS_OUT and refused.text == 'bad' and refused.object == key
        print(f'Packets in: {sample.values[PACKETS_IN]}; time {sample.time_unix_ns}')
        print(f'Unjoined: {unjoined.keys["tmName"]}; no matching object')
        print(f'Refused: {refused.statistic}; raw value {refused.text}')


def check_workload() -> None:
    # A workload with one pool and two members. The second member is not on the device.
    document = '''
version: 1
application: checkout
owner: payments
components:
  service:
    kind: ltm/pool
    role: edge
    name: /P/web
    spec: {members: {"/P/node:80": {ratio: 1}, "/P/gone:80": {ratio: 1}}}
'''
    with Adaptor.open({'edge-a': RestDriver(Connection.exchange(CapturedReplies()))}) as adaptor:
        device = adaptor.device('edge-a')
        # Read the state of each object of the workload. Nothing changes on the device.
        reports: list[ObjectStatus] = device.workload_status(document, placement={'edge': 'edge-a'})
        # The state has three forms: a status, no status from the device, and no object.
        by_name = {report.key.name: report for report in reports}
        web = by_name['/P/web']
        node = by_name['/P/node:80']
        gone = by_name['/P/gone:80']
        assert (web.state, web.enabled, web.reason) == ('available', 'disabled', 'The pool is available')
        assert (node.state, node.no_status) == ('unknown', 'not-reported')
        assert (gone.state, gone.no_status) == ('absent', None)
        print(f'{web.key.name}: {web.state}; reported enabled state {web.enabled}')
        print(f'{node.key.name}: {node.state}; {node.no_status}')
        print(f'{gone.key.name}: {gone.state}')

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workload", action="store_true", help="read workload status instead of statistics")
    if parser.parse_args().workload:
        check_workload()
    else:
        check_statistics()
