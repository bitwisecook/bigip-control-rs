# Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Read cache headers without returning the configuration payloads."""

import base64
import hashlib
import json
import os
import re
import subprocess
import sys
import xml.etree.ElementTree as ET


def revision(entry):
    if entry is None:
        return None
    timestamp = int(entry.findtext("timestamp"))
    commit = int(entry.findtext("id"))
    if timestamp == 0 and commit == 0:
        return None
    originator = entry.findtext("originator")
    if originator and not originator.startswith("/"):
        originator = "/Common/" + originator
    return dict(timestamp=timestamp, id=commit, originator=originator)


def read_command(argument):
    with open("/dev/null", "wb") as diagnostics:
        command = subprocess.Popen(
            ["/usr/bin/timeout", "10", "/usr/bin/tmsh", "-q", "-c", argument],
            stdout=subprocess.PIPE,
            stderr=diagnostics,
        )
        limit = 8 * 1024 * 1024
        data = command.stdout.read(limit + 1)
        if len(data) > limit:
            command.kill()
            command.wait()
            raise SystemExit(1)
        if command.wait() != 0:
            raise SystemExit(1)
    return data


def document(data, parser=None):
    start = data.index(b"<devicegroup ")
    end = data.index(b"</devicegroup>", start) + len(b"</devicegroup>")
    if b"<devicegroup " in data[end:]:
        raise SystemExit(1)
    return ET.fromstring(data[start:end], parser=parser)


def group_name(root):
    name = root.attrib["name"]
    if not name.startswith("/"):
        name = "/Common/" + name
    return name


def inspect(root):
    transactions = []
    for entry in root.findall("transaction"):
        transactions.append(dict(
            previous=revision(entry.find("baseline_commit_id")),
            pending=revision(entry.find("commit_id")),
        ))
    return dict(group=group_name(root), messages=len(root.findall("message")), transactions=transactions)


# The script reads two length-prefixed messages as Tcl lists. The messages
# are never interpreted as Tcl scripts or substituted into the script text.
POOL_CHANGES = b"""
fconfigure stdin -encoding binary -translation binary
proc pool_fields {} {
    if {[gets stdin length] < 1 || ![string is integer -strict $length] || $length < 1 || $length > 4096} {
        exit 1
    }
    set command [encoding convertfrom utf-8 [read stdin $length]]
    if {[llength $command] != 2 || [lindex $command 0] ne {create_if}} { exit 1 }
    set object [lindex $command 1]
    if {[llength $object] != 2 || [lindex $object 0] ne {pool}} { exit 1 }
    set words [lindex $object 1]
    if {[llength $words] % 2} { exit 1 }
    set fields [dict create]
    foreach {key value} $words {
        if {![regexp {^pool_[a-z0-9_]+$} $key] || [dict exists $fields $key]} { exit 1 }
        dict set fields $key $value
    }
    return $fields
}
set before [pool_fields]
set after [pool_fields]
if {[lsort [dict keys $before]] ne [lsort [dict keys $after]]} { exit 1 }
set object [dict get $after pool_name]
if {![regexp {^/[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)+$} $object]} { exit 1 }
set modes [dict create 0 round-robin 2 least-connections-member]
puts $object
foreach key [lsort [dict keys $before]] {
    set previous [dict get $before $key]
    set pending [dict get $after $key]
    if {$previous eq $pending || $key eq {pool_transaction_id}} { continue }
    switch -exact -- $key {
        pool_description {
            if {$previous eq {} || $pending eq {}} { exit 1 }
            set field description
        }
        pool_lb_mode {
            set previous [dict get $modes $previous]
            set pending [dict get $modes $pending]
            set field load-balancing-mode
        }
        default { exit 1 }
    }
    binary scan [encoding convertto utf-8 $previous] H* before_hex
    binary scan [encoding convertto utf-8 $pending] H* after_hex
    puts $field
    puts $before_hex
    puts $after_hex
}
"""


def pool_fields(before, after):
    read_end, write_end = os.pipe()
    try:
        with os.fdopen(write_end, "wb") as program:
            program.write(POOL_CHANGES)
        inputs = [entry.encode("utf-8") for entry in (before, after)]
        if any(len(entry) > 4096 for entry in inputs):
            return None
        data = b"".join(str(len(entry)).encode("ascii") + b"\n" + entry for entry in inputs)
        with open("/dev/null", "wb") as diagnostics:
            interpreter = subprocess.Popen(
                ["/bin/tclsh", "/dev/fd/" + str(read_end)],
                pass_fds=(read_end,),
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=diagnostics,
            )
            try:
                output, _ = interpreter.communicate(data, timeout=5)
            except subprocess.TimeoutExpired:
                interpreter.kill()
                interpreter.communicate()
                return None
        if interpreter.returncode != 0:
            return None
        items = output.decode("ascii").splitlines()
        if not items:
            return None
        object_name, lines = items[0], items[1:]
        if not lines or len(lines) % 3:
            return None
        digest = lambda value: list(hashlib.sha256(bytes(bytearray.fromhex(value))).digest())
        changes = [dict(field=field, before=digest(previous), after=digest(pending))
                   for field, previous, pending in zip(lines[::3], lines[1::3], lines[2::3])]
        return dict(object=object_name, changes=changes)
    finally:
        os.close(read_end)


def cached_messages(root):
    entries = []
    queued = []
    for row in root:
        if row.tag == "message" and len(row) == 1 and row[0].tag is ET.Comment:
            queued.append(row[0].text)
        elif row.tag == "transaction":
            entries.append((row, queued))
            queued = []
        else:
            return None
    return None if queued else entries


def matches(mark, revision_tuple):
    return mark == {key: revision_tuple[key] for key in ("originator", "id", "timestamp")}


def compare_pool(cache, configuration, intent):
    group = intent["target"]["group"]
    if not re.search(br"(?m)^\s+asm-sync disabled\s*$", configuration):
        return None
    parser = ET.XMLParser(target=ET.TreeBuilder(insert_comments=True))
    root = document(cache, parser)
    if group_name(root) != group:
        return None
    entries = cached_messages(root)
    if entries is None or len(entries) < 2:
        return None
    (before, before_messages), (after, after_messages) = entries[-2:]
    if len(before_messages) != 1 or len(after_messages) != 1:
        return None
    previous = intent["previous"]
    if not (
        matches(revision(before.find("commit_id")), previous)
        and matches(revision(after.find("baseline_commit_id")), previous)
        and matches(revision(after.find("commit_id")), intent["target"]["expected"])
    ):
        return None
    return pool_fields(before_messages[0], after_messages[0])


try:
    cache = read_command(base64.b64decode(sys.argv[1]))
    if len(sys.argv) == 2:
        print(json.dumps(inspect(document(cache))))
    else:
        intent = json.loads(base64.b64decode(sys.argv[2]))
        configuration = read_command(base64.b64decode(sys.argv[3]))
        print(json.dumps(compare_pool(cache, configuration, intent)))
except Exception:
    # Parser errors can include the protected configuration, so keep them local.
    raise SystemExit(1)
