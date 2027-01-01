# SPDX-License-Identifier: MIT

"""Installed native log reader evidence and continuity behaviour."""

from datetime import datetime, timedelta, timezone
from unittest import TestCase

from bigip_control.adaptor.logs import LogKind, LogOrigin, LogReader, LogSource

_NOW = datetime(2026, 12, 28, 4, 14, 30, 123456, tzinfo=timezone(timedelta(hours=2)))
_AUDIT = (
    b"Dec 28 04:14:30 foreign-host notice tmsh[4]: "
    b"01420002:5: AUDIT - pid=4 status=[Command OK] cmd_data=modify ltm pool "
    b"/Common/backend description never-retained\n"
)
_LTM = (
    b"Dec 24 03:55:37 foreign-host notice mcpd[20903]: 01070638:5: "
    b"Pool /Common/backend member 192.0.2.20:443 monitor status down.\n"
)


class LogReaderTests(TestCase):
    def test_partial_audit_rejects_bad_inputs_without_losing_origin(self):
        origin = LogOrigin(LogSource.AUDIT, "site", "machineId:lab", "21.1.0.4", "0.0.3")
        reader = LogReader(origin)
        half = len(_AUDIT) // 2
        self.assertEqual(reader.push(_AUDIT[:half], received_at=_NOW).evidence, ())
        with self.assertRaises(ValueError):
            reader.push(b"x" * 16385, received_at=_NOW)
        with self.assertRaises(ValueError):
            reader.push(_AUDIT[half:], received_at=_NOW.replace(tzinfo=None))
        batch = reader.push(_AUDIT[half:], received_at=_NOW)
        del reader
        self.assertEqual(batch.origin, origin)
        self.assertIs(batch.received_at.tzinfo, timezone.utc)
        self.assertEqual(batch.received_at, _NOW)
        self.assertEqual(len(batch.evidence), 1)
        event = batch.evidence[0]
        self.assertIs(event.kind, LogKind.MODIFIED)
        self.assertEqual(event.code, "01420002")
        self.assertEqual(event.pool.name, "/Common/backend")
        self.assertIsNone(event.member)
        self.assertNotIn("never-retained", repr(batch))

    def test_interruption_and_oversize_recover_at_a_record_boundary(self):
        origin = LogOrigin(LogSource.LTM, "site", "machineId:lab", "21.1.0.4", "0.0.3")
        reader = LogReader(origin)
        split = _LTM.index(b"01070638")
        self.assertEqual(reader.push(_LTM[:split], received_at=_NOW).evidence, ())
        gap, = reader.interrupted(received_at=_NOW).evidence
        self.assertIs(gap.kind, LogKind.INTERRUPTED)
        self.assertIsNone(gap.code)
        self.assertEqual(reader.push(_LTM[split:], received_at=_NOW).evidence, ())
        self.assertEqual(reader.push(b"x" * 16384, received_at=_NOW).evidence, ())
        gap, report = reader.push(b"x\n" + _LTM, received_at=_NOW).evidence
        self.assertIs(gap.kind, LogKind.OVERSIZE_FRAME)
        self.assertIs(report.kind, LogKind.MONITOR_DOWN)
        self.assertEqual(report.pool.name, "/Common/backend")
        self.assertEqual(report.member, "192.0.2.20:443")
