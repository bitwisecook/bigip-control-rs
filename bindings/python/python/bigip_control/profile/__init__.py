# SPDX-License-Identifier: MIT

"""Read iRule timing counters, replay profiler events and decode bytecode."""

from bisect import bisect_left
from dataclasses import asdict, dataclass
from typing import Literal

from bigip_control._native import Providers, RestDriver
from bigip_control._protocol import call, request


@dataclass(frozen=True)
class Capture:
    virtual_path: str
    rule: str
    event: str
    records: str
    newest_first: bool = False


@dataclass(frozen=True)
class BytecodeRecord:
    code_hex: str
    source_hex: str
    command_count: int
    command_map_hex: str
    command_map_offsets: tuple[int, int, int, int]
    literal_hex: tuple[str, ...] | None = None


@dataclass(frozen=True, kw_only=True)
class Bytecode:
    """A captured instruction stream and its command map."""

    code: bytes
    source: bytes
    command_count: int
    command_map: bytes
    command_map_offsets: tuple[int, int, int, int]
    literals: tuple[bytes, ...] | None = None

    def _record(self) -> BytecodeRecord:
        return BytecodeRecord(
            code_hex=self.code.hex(),
            source_hex=self.source.hex(),
            command_count=self.command_count,
            command_map_hex=self.command_map.hex(),
            command_map_offsets=self.command_map_offsets,
            literal_hex=None if self.literals is None else tuple(value.hex() for value in self.literals),
        )


@dataclass(frozen=True)
class Frame:
    frame: Literal["event", "rule", "rule_vm", "command", "command_vm"]
    subject: str
    parent: int | None
    first_line: int
    last_line: int | None
    first_raw_time: int
    last_raw_time: int | None
    flow: str
    tmm: str


@dataclass(frozen=True)
class OpcodeOccurrence:
    opcode: str
    parent: int
    line: int


@dataclass(frozen=True)
class StackCount:
    stack: tuple[str, ...]
    count: int


@dataclass(frozen=True)
class Replay:
    frames: tuple[Frame, ...]
    instructions: tuple[OpcodeOccurrence, ...]
    command_stacks: tuple[StackCount, ...]
    opcode_stacks: tuple[StackCount, ...]
    malformed_lines: tuple[int, ...]
    incomplete_events: int
    unattributed_records: int
    capture_notices: tuple[int, ...]


def _counter(raw: str | None) -> int | None:
    return int(raw) if raw is not None else None


@dataclass(frozen=True)
class EventTiming:
    """Execution counts and CPU cycles for one event and priority.

    A counter is None if the response does not contain it.
    """

    event: str
    priority: int | None
    executions: int | None
    failures: int | None
    aborts: int | None
    min_cycles: int | None
    avg_cycles: int | None
    max_cycles: int | None


@dataclass(frozen=True)
class RuleTiming:
    """The timing counters of one iRule."""

    path: str
    generation: int | None
    events: tuple[EventTiming, ...]
    warning: str | None = None


@dataclass(frozen=True)
class DeviceIdentity:
    """The device member and the software version that a read found."""

    member: str
    version: str
    build: str


@dataclass(frozen=True)
class TimingSample:
    """Timing counters and the appliance that returned them."""

    device: DeviceIdentity
    timing: RuleTiming


def _rule_timing(result: dict) -> RuleTiming:
    return RuleTiming(
        path=result["path"],
        generation=_counter(result["generation"]),
        warning=result["warning"],
        events=tuple(
            EventTiming(
                row["event"], _counter(row["priority"]), _counter(row["executions"]),
                _counter(row["failures"]), _counter(row["aborts"]), _counter(row["min_cycles"]),
                _counter(row["avg_cycles"]), _counter(row["max_cycles"]),
            )
            for row in result["events"]
        ),
    )


def _timing_sample(result: dict) -> TimingSample:
    return TimingSample(DeviceIdentity(**result["device"]), _rule_timing(result["timing"]))


def sample_timing(
    driver: RestDriver, rule: str, *, providers: Providers | None = None, timeout: float | None = None,
) -> TimingSample:
    """Read the timing counters of an iRule, such as ``/Common/select``.

    The ``providers`` give the password of the account. ``timeout`` is the limit in seconds; after
    it, the read raises ``TimeoutError``. Raises a :class:`~bigip_control.errors.BigipError` if a
    request fails, or if the identity of the appliance changes during the read.
    """
    return _timing_sample(call(driver, "profile_timing_sample", {"rule": rule}, providers, timeout))


def parse_timing(rule: str, document: str) -> RuleTiming:
    """Decode the original JSON text of a saved rule stats response.

    A counter is None if the response does not contain it. The cycle counters are
    for the full event handler.
    """
    return _rule_timing(request("profile_timing_decode", {"rule": rule, "document": document}))


def replay(capture: Capture) -> Replay:
    """Build the frames and the stack counts of a profiler capture."""
    result = request("profile_replay", asdict(capture))
    return Replay(
        frames=tuple(
            Frame(**(frame | {
                "first_raw_time": int(frame["first_raw_time"]),
                "last_raw_time": _counter(frame["last_raw_time"]),
            }))
            for frame in result["frames"]
        ),
        instructions=tuple(OpcodeOccurrence(**item) for item in result["instructions"]),
        command_stacks=tuple(StackCount(tuple(row["stack"]), int(row["count"])) for row in result["command_stacks"]),
        opcode_stacks=tuple(StackCount(tuple(row["stack"]), int(row["count"])) for row in result["opcode_stacks"]),
        malformed_lines=tuple(result["malformed_lines"]),
        incomplete_events=result["incomplete_events"],
        unattributed_records=result["unattributed_records"],
        capture_notices=tuple(result["capture_notices"]),
    )


@dataclass(frozen=True)
class SourceRange:
    start_byte: int
    end_byte: int
    start_line: int
    end_line: int


@dataclass(frozen=True)
class Operand:
    kind: Literal["int1", "int4", "uint1", "uint4"]
    value: int


@dataclass(frozen=True)
class Instruction:
    pc: int
    opcode: int
    mnemonic: str
    operand_hex: str
    operands: tuple[Operand, ...]
    literal_index: int | None
    target_pc: int | None
    fallthrough_pc: int | None
    source: SourceRange | None
    executions: int | None


@dataclass(frozen=True)
class BasicBlock:
    start_pc: int
    end_pc: int


@dataclass(frozen=True)
class FlowEdge:
    from_pc: int
    to_pc: int
    kind: Literal["taken", "fallthrough", "goto"]
    lane: int


@dataclass(frozen=True)
class ControlFlow:
    blocks: tuple[BasicBlock, ...]
    edges: tuple[FlowEdge, ...]


@dataclass(frozen=True)
class Disassembly:
    build: str
    handler_source: str
    handler_source_sha256: str
    literal_hex: tuple[str, ...] | None
    instructions: tuple[Instruction, ...]
    control_flow: ControlFlow

    def instruction_at(self, pc: int) -> Instruction | None:
        """Return the instruction at ``pc``, or None if no instruction starts there."""
        index = bisect_left(self.instructions, pc, key=lambda instruction: instruction.pc)
        if index < len(self.instructions) and self.instructions[index].pc == pc:
            return self.instructions[index]
        return None

    def target(self, instruction: Instruction) -> Instruction | None:
        """Return the jump target of an instruction, or None if it has no target."""
        return None if instruction.target_pc is None else self.instruction_at(instruction.target_pc)


def disassemble(record: Bytecode | BytecodeRecord) -> Disassembly:
    """Decode bytecode into instructions, source ranges and control flow."""
    wire = record._record() if isinstance(record, Bytecode) else record
    result = request("profile_disassemble", asdict(wire))
    flow = result["control_flow"]
    return Disassembly(
        build=result["build"],
        handler_source=result["handler_source"],
        handler_source_sha256=result["handler_source_sha256"],
        literal_hex=tuple(result["literal_hex"]) if result["literal_hex"] is not None else None,
        instructions=tuple(
            Instruction(**(row | {
                "operands": tuple(Operand(**operand) for operand in row["operands"]),
                "source": SourceRange(**row["source"]) if row["source"] is not None else None,
                "executions": _counter(row["executions"]),
            }))
            for row in result["instructions"]
        ),
        control_flow=ControlFlow(
            blocks=tuple(BasicBlock(**block) for block in flow["blocks"]),
            edges=tuple(FlowEdge(**edge) for edge in flow["edges"]),
        ),
    )
