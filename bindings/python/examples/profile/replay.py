# SPDX-License-Identifier: MIT

"""Reconstruct event frames and instruction counts from a saved profiler trace."""

from argparse import ArgumentParser
from dataclasses import replace
from pathlib import Path

from bigip_control import profile


def describe_capture(capture: profile.Capture):
    # The replay makes the frames and the counts from the lines of the trace.
    report: profile.Replay = profile.replay(capture)
    print(f"Trace: {len(report.frames)} frames, {len(report.instructions)} opcode occurrences")
    if report.instructions:
        # Each instruction belongs to a frame, which is one call of the event.
        instruction: profile.OpcodeOccurrence = report.instructions[0]
        frame: profile.Frame = report.frames[instruction.parent]
        print(f"First opcode: {instruction.opcode}; parent frame {frame.frame}")
    if report.opcode_stacks:
        # The same stack of calls can be there many times. The count tells how many.
        stack: profile.StackCount = report.opcode_stacks[0]
        print(f"First stack count: {stack.count}; final operation {stack.stack[-1]}")
    print(f"Diagnostics: {len(report.malformed_lines)} malformed, {report.incomplete_events} incomplete events")


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("virtual")
    parser.add_argument("rule")
    parser.add_argument("event")
    parser.add_argument("trace", type=Path)
    parser.add_argument("--newest-first", action="store_true", help="The saved trace is newest first")
    parser.add_argument("--compare-first-record", action="store_true", help="Also replay only the first event record")
    args = parser.parse_args()
    # Read the trace from a file. Tell the library if its newest line is the first one.
    records = args.trace.read_text(encoding="utf-8")
    capture = profile.Capture(args.virtual, args.rule, args.event, records, newest_first=args.newest_first)
    describe_capture(capture)
    if args.compare_first_record:
        # A trace with only the first line has an event without an end. The library counts it.
        lines = records.splitlines()
        first = lines[-1 if args.newest_first else 0] if lines else ""
        incomplete = profile.replay(replace(capture, records=first))
        count = incomplete.incomplete_events
        unit = "event" if count == 1 else "events"
        print(f"First record alone: {count} incomplete {unit}")


if __name__ == "__main__":
    main()
