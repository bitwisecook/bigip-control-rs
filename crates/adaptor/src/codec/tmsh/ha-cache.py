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


# The script reads length-prefixed messages as Tcl lists. The messages
# are never interpreted as Tcl scripts or substituted into the script text.
NATIVE_CHANGES = b"""
fconfigure stdin -encoding binary -translation binary
proc native_fields {action} {
    if {[gets stdin length] < 1 || ![string is integer -strict $length] || $length < 1 || $length > 4096} {
        exit 1
    }
    set command [encoding convertfrom utf-8 [read stdin $length]]
    if {[llength $command] != 2 || [lindex $command 0] ne $action} { exit 1 }
    set object [lindex $command 1]
    if {[llength $object] != 2} { exit 1 }
    set kind [lindex $object 0]
    if {$kind ni {pool monitor} &&
        !($action eq {create} && $kind in {monitor_param value_list class_string_item})} { exit 1 }
    set words [lindex $object 1]
    if {[llength $words] % 2} { exit 1 }
    set fields [dict create]
    foreach {key value} $words {
        if {![string match ${kind}_* $key] || ![regexp {^[a-z0-9_]+$} $key] || [dict exists $fields $key]} { exit 1 }
        dict set fields $key $value
    }
    return [list $kind $fields]
}
proc emit_change {field previous pending} {
    binary scan [encoding convertto utf-8 $previous] H* before_hex
    binary scan [encoding convertto utf-8 $pending] H* after_hex
    puts "field $field $before_hex $after_hex"
}
proc monitor_seconds {fields key} {
    # Native seconds and milliseconds are two representations of one value.
    set seconds [dict get $fields monitor_$key]
    set milliseconds [dict get $fields monitor_${key}_ms]
    if {![regexp {^[1-9][0-9]{0,6}$} $seconds] || $seconds > 4294967 ||
        ![regexp {^[1-9][0-9]{0,9}$} $milliseconds] || $milliseconds != 1000 * $seconds} {
        exit 1
    }
    return $seconds
}
proc monitor_changes {before after} {
    if {[dict get $before monitor_mon_type] ne {4} || [dict get $after monitor_mon_type] ne {4}} { exit 1 }
    foreach key [dict keys $before] {
        if {$key ni {monitor_timeout monitor_timeout_ms monitor_transaction_id} &&
            [dict get $before $key] ne [dict get $after $key]} { exit 1 }
    }
    set previous [monitor_seconds $before timeout]
    set pending [monitor_seconds $after timeout]
    if {$previous eq $pending} { return 0 }
    emit_change timeout $previous $pending
    return 1
}
proc pool_mode {mode} {
    return [dict get {0 round-robin 2 least-connections-member} $mode]
}
proc pool_changes {before after} {
    set count 0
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
                set previous [pool_mode $previous]
                set pending [pool_mode $pending]
                set field load-balancing-mode
            }
            default { exit 1 }
        }
        emit_change $field $previous $pending
        incr count
    }
    return $count
}
proc record_set {count action} {
    set records [dict create]
    for {set index 0} {$index < $count} {incr index} {
        lassign [native_fields $action] kind fields
        set object [dict get $fields ${kind}_name]
        if {![regexp {^/[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)+$} $object]} { exit 1 }
        set key [list $kind $object]
        if {[dict exists $records $key]} { exit 1 }
        dict set records $key $fields
    }
    return $records
}
proc checked_fields {observed fixed variable} {
    if {[lsort [dict keys $observed]] ne [lsort [concat [dict keys $fixed] $variable]]} { exit 1 }
    dict for {key expected} $fixed {
        if {[dict get $observed $key] ne $expected} { exit 1 }
    }
}
proc native_identifiers {kind fields} {
    foreach suffix {object_id transaction_id} {
        if {![regexp {^[0-9]{1,20}$} [dict get $fields ${kind}_$suffix]]} { exit 1 }
    }
}
proc empty_pool_create {pool object} {
    set defaults {
        pool_action_on_service_down 0
        pool_active_member_cnt 0
        pool_app_id {}
        pool_autoscale_group_id {}
        pool_available_member_cnt 0
        pool_disallow_nat 0
        pool_disallow_snat 0
        pool_dynamic_ratio_sum 0
        pool_gw_fs_device {}
        pool_ignore_persisted_weight 0
        pool_ip_tos_to_client 65535
        pool_ip_tos_to_server 65535
        pool_link_qos_to_client 65535
        pool_link_qos_to_server 65535
        pool_member_cnt 0
        pool_min_active_members 0
        pool_min_up_member_action 3
        pool_min_up_members 0
        pool_min_up_members_enable 0
        pool_monitor_rule {}
        pool_profile_cnt 0
        pool_queue_depth_limit 0
        pool_queue_on_connection_limit 0
        pool_queue_time_limit 0
        pool_reselect_tries 0
        pool_simple_timeout 0
        pool_slow_ramp_time 10
        pool_strict_app_updates 0
        pool_traffic_acceleration_status 0
        pool_up_member_cnt 0
        pool_update_status 0
    }
    dict set defaults pool_name $object
    dict set defaults pool_folder_name [file dirname $object]
    dict set defaults pool_leaf_name [file tail $object]
    dict set defaults pool_partition_id [lindex [split $object /] 1]
    checked_fields $pool $defaults {pool_description pool_lb_mode pool_object_id pool_status pool_transaction_id}
    # The generated identifiers are local bookkeeping. Require the exact
    # enabled and unevaluated status of a newly created empty pool.
    native_identifiers pool $pool
    set status [dict get $pool pool_status]
    set expected_status {
        generic_status_last_error {}
        generic_status_status_reason {}
        generic_status_disabled_parent_type eom
        generic_status_enabled_state 1
        generic_status_availability_state 3
    }
    if {[llength $status] != [llength $expected_status] || [dict size $status] != [dict size $expected_status]} { exit 1 }
    dict for {key expected} $expected_status {
        if {[dict get $status $key] ne $expected} { exit 1 }
    }
    set description [dict get $pool pool_description]
    if {$description eq {}} { exit 1 }
    set mode [pool_mode [dict get $pool pool_lb_mode]]
    binary scan [encoding convertto utf-8 $description] H* description_hex
    puts "object pool $object"
    puts "create $description_hex $mode"
}
proc transaction_fence_create {object transaction group item} {
    set fence [dict get $group value_list_name]
    if {[dict get $item class_string_item_name] ne $fence ||
        ![regexp {^bigip_fence_[0-9a-f]{12}_[0-9a-f]{16}$} [file tail $fence]] ||
        [file dirname $object] ne [file dirname $fence]} { exit 1 }
    set partition [lindex [split $fence /] 1]
    foreach {kind fields fixed changed} [list value_list $group {
        value_list_read_only 0 value_list_file_changed 0 value_list_file_name {}
        value_list_default 0 value_list_type 2 value_list_config_source 0 value_list_description {}
    } {} class_string_item $item {} {class_string_item_value class_string_item_data}] {
        dict set fixed ${kind}_name $fence
        dict set fixed ${kind}_transaction_id $transaction
        dict set fixed ${kind}_strict_app_updates 0
        dict set fixed ${kind}_app_id {}
        dict set fixed ${kind}_folder_name [file dirname $fence]
        dict set fixed ${kind}_leaf_name [file tail $fence]
        dict set fixed ${kind}_partition_id $partition
        checked_fields $fields $fixed [concat $changed ${kind}_object_id]
        native_identifiers $kind $fields
    }
    set attempt [dict get $item class_string_item_value]
    set run [dict get $item class_string_item_data]
    if {![regexp {^(run-[0-9a-f]{16})[.][1-9][0-9]{0,5}$} $attempt ignored owner] ||
        $run ne $owner} { exit 1 }
    binary scan [encoding convertto utf-8 $attempt] H* attempt_hex
    binary scan [encoding convertto utf-8 $run] H* run_hex
    puts "object fence $fence"
    puts "create-fence $attempt_hex $run_hex"
}
proc fenced_pool_create {} {
    set records [record_set 3 create]
    foreach key [dict keys $records] {
        lassign $key kind object
        if {[info exists roots($kind)]} { exit 1 }
        set roots($kind) [dict get $records $key]
    }
    set object [dict get $roots(pool) pool_name]
    empty_pool_create $roots(pool) $object
    transaction_fence_create $object [dict get $roots(pool) pool_transaction_id] $roots(value_list) $roots(class_string_item)
}
proc http_monitor_create {monitor} {
    set object [dict get $monitor monitor_name]
    if {![regexp {^/[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)+$} $object]} { exit 1 }
    set folder [file dirname $object]
    set leaf [file tail $object]
    set partition [lindex [split $object /] 1]
    set fixed {
        monitor_owner 1
        monitor_strict_app_updates 0
        monitor_app_id {}
        monitor_adaptive_sampling_timespan 300
        monitor_adaptive_limit 200
        monitor_adaptive_divergence_value 25
        monitor_adaptive_divergence_type 1
        monitor_adaptive 0
        monitor_flags 140
        monitor_enabled 1
        monitor_ignore_down_response 0
        monitor_check_until_up 0
        monitor_manual_resume 0
        monitor_transparent 0
        monitor_reverse 0
        monitor_host_addr {}
        monitor_port any
        monitor_addr 0.0.0.0
        monitor_addr_type 1
        monitor_probe_num_successes 0
        monitor_probe_num_probes 0
        monitor_probe_timeout 0
        monitor_probe_interval 0
        monitor_time_until_up 0
        monitor_up_interval 0
        monitor_down_interval 0
        monitor_time_until_up_ms 0
        monitor_up_interval_ms 0
        monitor_down_interval_ms 0
        monitor_mon_type 4
        monitor_get_defaults_from /Common/http
        monitor_description {}
    }
    dict set fixed monitor_name $object
    dict set fixed monitor_folder_name $folder
    dict set fixed monitor_leaf_name $leaf
    dict set fixed monitor_partition_id $partition
    checked_fields $monitor $fixed {
        monitor_interval monitor_interval_ms monitor_timeout monitor_timeout_ms
        monitor_object_id monitor_transaction_id
    }
    native_identifiers monitor $monitor
    set interval [monitor_seconds $monitor interval]
    set timeout [monitor_seconds $monitor timeout]
    set parameters {
        IP_TOS= {100 0}
        PASSWORD= {5 ***}
        RECVDISABLE= {34 {}}
        RECV_I= {3 {}}
        SEND= {1 {GET /\\r\\n}}
        USERNAME= {4 {}}
    }
    set fixed [dict create monitor_param_owner 1 monitor_param_strict_app_updates 0 monitor_param_app_id {}         monitor_param_mon_name $object monitor_param_folder_name $folder monitor_param_leaf_name $leaf         monitor_param_partition_id $partition monitor_param_transaction_id [dict get $monitor monitor_transaction_id]]
    set seen [dict create]
    set custom [dict create]
    for {set index 0} {$index < [dict size $parameters]} {incr index} {
        lassign [native_fields create] kind fields
        if {$kind ne {monitor_param}} { exit 1 }
        checked_fields $fields $fixed {monitor_param_object_id monitor_param_pkey monitor_param_ptype monitor_param_pvalue}
        native_identifiers monitor_param $fields
        set key [dict get $fields monitor_param_pkey]
        set actual [list [dict get $fields monitor_param_ptype] [dict get $fields monitor_param_pvalue]]
        if {[dict exists $seen $key] || ![dict exists $parameters $key]} { exit 1 }
        set expected [dict get $parameters $key]
        if {$actual ne $expected} {
            if {$key ni {SEND= RECV_I=} || [lindex $actual 0] ne [lindex $expected 0]} { exit 1 }
            set value [lindex $actual 1]
            if {$value eq {} || [string length $value] > 640} { exit 1 }
            binary scan [encoding convertto utf-8 $value] H* encoded
            dict set custom $key $encoded
        }
        dict set seen $key 1
    }
    puts "object monitor $object"
    if {[dict size $custom] == 0} {
        puts "create-monitor $interval $timeout"
    } elseif {[dict exists $custom SEND=] && [dict exists $custom RECV_I=]} {
        puts "create-request-monitor $interval $timeout [dict get $custom SEND=] [dict get $custom RECV_I=]"
    } else { exit 1 }
}
if {[gets stdin count] < 1 || $count ni {-9 -7 -3 -1 1 2}} { exit 1 }
if {$count == -1} {
    set records [record_set 1 create]
    lassign [lindex [dict keys $records] 0] kind object
    if {$kind ne {pool}} { exit 1 }
    empty_pool_create [dict get $records [list $kind $object]] $object
    exit 0
}
if {$count == -3} {
    fenced_pool_create
    exit 0
}
if {$count in {-9 -7}} {
    if {$count == -9} {
        lassign [native_fields create] group_kind group
        if {$group_kind ne {value_list}} { exit 1 }
    }
    lassign [native_fields create] kind monitor
    if {$kind ne {monitor}} { exit 1 }
    if {$count == -9} {
        # MCP inserts the monitor root between the fence group and its item.
        lassign [native_fields create] item_kind item
        if {$item_kind ne {class_string_item}} { exit 1 }
    }
    http_monitor_create $monitor
    if {$count == -9} {
        transaction_fence_create [dict get $monitor monitor_name] [dict get $monitor monitor_transaction_id] $group $item
    }
    exit 0
}
set prior [record_set $count create_if]
set pending [record_set $count create_if]
set roots [lsort [dict keys $prior]]
if {$roots ne [lsort [dict keys $pending]]} { exit 1 }
foreach key $roots {
    lassign $key kind object
    set before [dict get $prior $key]
    set after [dict get $pending $key]
    if {[lsort [dict keys $before]] ne [lsort [dict keys $after]]} { exit 1 }
    puts "object $kind $object"
    switch -exact -- $kind {
        pool { set fields [pool_changes $before $after] }
        monitor { set fields [monitor_changes $before $after] }
    }
    if {$fields == 0} { exit 1 }
}
"""


def request_monitor_digest(interval, timeout, send, recv):
    # Keep request contents inside the protected reader. Only the exact Shop
    # GET form and a status matcher can become a reviewed creation.
    if not re.fullmatch(
        rb"GET /[A-Za-z0-9._~/%-]{0,255} HTTP/1\.1\\r\\nHost: [A-Za-z0-9.-]{1,253}"
        rb"\\r\\nConnection: close\\r\\n\\r\\n", send
    ) or not re.fullmatch(rb"\^HTTP/1\\\.\[01\] 2[0-9]{2} ", recv):
        return None
    sha = lambda value: hashlib.sha256(value).digest()
    return list(sha(b"estate-reviewed-http-request-monitor-v1" + interval + timeout + sha(send) + sha(recv)))


def native_fields(before, after):
    read_end, write_end = os.pipe()
    try:
        with os.fdopen(write_end, "wb") as program:
            program.write(NATIVE_CHANGES)
        inputs = [entry.encode("utf-8") for entry in before + after]
        if any(len(entry) > 4096 for entry in inputs):
            return None
        data = str(len(before) or -len(after)).encode("ascii") + b"\n"
        data += b"".join(str(len(entry)).encode("ascii") + b"\n" + entry for entry in inputs)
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
        digest = lambda value: list(hashlib.sha256(bytes(bytearray.fromhex(value))).digest())
        records = []
        for line in output.decode("ascii").splitlines():
            record = line.split(" ")
            if record[0] == "object" and len(record) == 3:
                kind, name = record[1:]
                records.append(dict(kind=kind, object=name, changes=[]))
            elif record[0] == "field" and len(record) == 4 and records:
                field, previous, pending = record[1:]
                records[-1]["changes"].append(dict(field=field, before=digest(previous), after=digest(pending)))
            elif record[0] == "create" and len(record) == 3 and not before and len(records) == 1:
                description, mode = record[1:]
                sha = lambda value: hashlib.sha256(value).digest()
                material = b"estate-reviewed-empty-pool-v1" + sha(bytes.fromhex(description)) + sha(mode.encode("ascii"))
                records[0]["changes"].append(dict(field="empty-pool", before=None, after=list(sha(material))))
            elif record[0] == "create-monitor" and len(record) == 3 and not before and len(records) == 1:
                interval, timeout = (int(value).to_bytes(4, "big") for value in record[1:])
                material = b"estate-reviewed-default-http-monitor-v1" + interval + timeout
                records[0]["changes"].append(dict(
                    field="default-http-monitor", before=None, after=list(hashlib.sha256(material).digest()),
                ))
            elif record[0] == "create-request-monitor" and len(record) == 5 and not before and len(records) == 1:
                interval, timeout = (int(value).to_bytes(4, "big") for value in record[1:3])
                send, recv = (bytes.fromhex(value) for value in record[3:])
                fingerprint = request_monitor_digest(interval, timeout, send, recv)
                if fingerprint is None:
                    return None
                records[0]["changes"].append(dict(field="http-request-monitor", before=None, after=fingerprint))
            elif record[0] == "create-fence" and len(record) == 3 and not before and len(after) in (3, 9) and len(records) == 2:
                attempt, run = record[1:]
                sha = lambda value: hashlib.sha256(value).digest()
                material = b"estate-reviewed-native-fence-v1" + sha(bytes.fromhex(attempt)) + sha(bytes.fromhex(run))
                records[-1]["changes"].append(dict(field="transaction-fence", before=None, after=list(sha(material))))
            else:
                return None
        expected_objects = len(after) if before else (2 if len(after) in (3, 9) else 1)
        if len(records) != expected_objects or not all(item["changes"] for item in records):
            return None
        if not before and len(after) in (3, 9):
            resource, fence = records
            native_kind = "pool" if len(after) == 3 else "monitor http"
            label = "ltm " + native_kind + " " + resource["object"]
            prefix = "bigip_fence_" + hashlib.sha256(label.encode()).hexdigest()[:12] + "_"
            if not fence["object"].rsplit("/", 1)[-1].startswith(prefix):
                return None
        return records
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


def monitor_has_no_credentials(name):
    # The cache masks the password even for a credential-free monitor.
    # Prove absence using the same protected, revision-bracketed writer.
    if not re.fullmatch(r"/[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)+", name):
        return False
    if any(segment in (".", "..") for segment in name.split("/")):
        return False
    view = read_command("list /ltm monitor http " + name + " password username defaults-from")
    lines = view.splitlines()
    if not lines or lines[-1] != b"}":
        return False
    header = re.fullmatch(br"ltm monitor http ([A-Za-z0-9_./-]+) \{", lines[0])
    if header is None:
        return False
    native_name = name.encode("ascii")
    fields = {}
    for line in lines[1:-1]:
        match = re.fullmatch(br"    (adaptive|password|username|defaults-from|partition) ([A-Za-z0-9_./-]+)", line)
        if match is None or match[1] in fields:
            return False
        fields[match[1]] = match[2]
    partition = name.split("/")[1].encode("ascii")
    selected = fields.pop(b"partition", None)
    if header[1].lstrip(b"/") != native_name.lstrip(b"/"):
        if selected != partition or header[1] != native_name.rsplit(b"/", 1)[1]:
            return False
    parent = fields.pop(b"defaults-from", b"")
    adaptive = fields.pop(b"adaptive", None)
    return (
        selected in (None, partition)
        and adaptive in (None, b"disabled")
        and parent in (b"/Common/http", b"http")
        and fields == {b"password": b"none", b"username": b"none"}
    )


def compare_native(cache, configuration, intent):
    group = intent["target"]["group"]
    def has(line):
        return re.search(br"(?m)^[ \t]+" + line + br"[ \t]*$", configuration) is not None
    if not has(b"asm-sync disabled"):
        return None
    if not (has(b"type sync-only") or (has(b"type sync-failover") and has(b"network-failover enabled"))):
        return None
    parser = ET.XMLParser(target=ET.TreeBuilder(insert_comments=True))
    root = document(cache, parser)
    if group_name(root) != group:
        return None
    entries = cached_messages(root)
    if not entries:
        return None
    after, after_messages = entries[-1]
    previous = intent["previous"]
    if not (
        matches(revision(after.find("baseline_commit_id")), previous)
        and matches(revision(after.find("commit_id")), intent["target"]["expected"])
    ):
        return None
    before_messages = []
    if len(entries) >= 2:
        before, before_messages = entries[-2]
        if not matches(revision(before.find("commit_id")), previous):
            return None
    if len(after_messages) == 1 and after_messages[0].split(None, 1)[:1] == ["create"]:
        # A full predecessor leaves no incremental message for that commit.
        # An own create plus the exact baseline header proves prior absence.
        return native_fields([], after_messages)
    if len(after_messages) in (7, 9):
        created = native_fields([], after_messages)
        if created is not None and monitor_has_no_credentials(created[0]["object"]):
            return created
        return None
    if len(after_messages) == 3:
        return native_fields([], after_messages)
    if len(before_messages) not in (1, 2) or len(before_messages) != len(after_messages):
        return None
    return native_fields(before_messages, after_messages)


try:
    cache = read_command(base64.b64decode(sys.argv[1]))
    if len(sys.argv) == 2:
        print(json.dumps(inspect(document(cache))))
    else:
        intent = json.loads(base64.b64decode(sys.argv[2]))
        configuration = read_command(base64.b64decode(sys.argv[3]))
        print(json.dumps(compare_native(cache, configuration, intent)))
except Exception:
    # Parser errors can include the protected configuration, so keep them local.
    raise SystemExit(1)
