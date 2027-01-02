# Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Read cache headers without returning the configuration payloads."""

import base64
import hashlib
import ipaddress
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
    if {[llength $command] != 2} { exit 1 }
    set verb [lindex $command 0]
    set object [lindex $command 1]
    if {[llength $object] != 2} { exit 1 }
    set kind [lindex $object 0]
    if {$action eq {listener-activation}} {
        if {$kind eq {virtual_server}} {
            if {$verb ne {create_if}} { exit 1 }
        } elseif {$kind ni {value_list class_string_item} || $verb ne {create}} { exit 1 }
    } elseif {$action eq {disabled-listener}} {
        if {$verb ne {create} || $kind ni {
            virtual_address virtual_server virtual_server_profile virtual_server_policy
            value_list class_string_item
        }} { exit 1 }
    } elseif {$action eq {waf-draft}} {
        if {$verb ne {create} || $kind ni {
            folder policy_base policy_rule policy_action value_list class_string_item
        }} { exit 1 }
    } elseif {$action eq {waf-publication}} {
        if {$kind in {value_list class_string_item}} {
            if {$verb ne {create}} { exit 1 }
        } elseif {$verb ni {create obj_delete_if} || $kind ni {policy_base policy_rule policy_action}} { exit 1 }
    } elseif {$action eq {ssl-create}} {
        if {$kind eq {profile_clientssl}} {
            if {$verb ne {create_if}} { exit 1 }
        } elseif {$kind ni {clientssl_certkeychain value_list class_string_item} || $verb ne {create}} { exit 1 }
    } elseif {$verb ne $action || ($kind ni {pool monitor} &&
              !($action eq {create} && $kind in {monitor_param value_list class_string_item node_address pool_member}))} { exit 1 }
    set words [lindex $object 1]
    if {[llength $words] % 2} { exit 1 }
    set fields [dict create]
    foreach {key value} $words {
        if {![string match ${kind}_* $key] || ![regexp {^[a-z0-9_]+$} $key] || [dict exists $fields $key]} { exit 1 }
        dict set fields $key $value
    }
    return [list $kind $fields $verb]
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
proc pool_create {pool object monitor {count 1}} {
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
    set variable {pool_description pool_lb_mode pool_object_id pool_status pool_transaction_id}
    if {$monitor ne {}} {
        dict set defaults pool_member_cnt $count
        dict set defaults pool_monitor_rule $monitor
        dict unset defaults pool_up_member_cnt
        lappend variable pool_up_member_cnt
        set up [dict get $pool pool_up_member_cnt]
        if {$up ni {0 1 2} || $up > $count} { exit 1 }
    }
    checked_fields $pool $defaults $variable
    # The generated identifiers are local bookkeeping. Require the exact
    # enabled and unevaluated status of a newly created empty pool.
    native_identifiers pool $pool
    set status [dict get $pool pool_status]
    if {$monitor ne {}} {
        enabled_status $status
    } else {
        set expected_status {
            generic_status_last_error {}
            generic_status_status_reason {}
            generic_status_disabled_parent_type eom
            generic_status_enabled_state 1
            generic_status_availability_state 3
        }
        if {[llength $status] != [llength $expected_status]} { exit 1 }
        checked_fields $status $expected_status {}
    }
    set description [dict get $pool pool_description]
    if {$description eq {} && $count == 1} { exit 1 }
    set mode [pool_mode [dict get $pool pool_lb_mode]]
    binary scan [encoding convertto utf-8 $description] H* description_hex
    return [list $description_hex $mode]
}
proc empty_pool_create {pool object} {
    lassign [pool_create $pool $object {}] description mode
    puts "object pool $object"
    puts "create $description $mode"
}
proc transaction_fence_create {object transaction group item {emit 1}} {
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
    if {!$emit} { return }
    binary scan [encoding convertto utf-8 $attempt] H* attempt_hex
    binary scan [encoding convertto utf-8 $run] H* run_hex
    puts "object fence $fence"
    puts "create-fence $attempt_hex $run_hex"
}
proc enabled_status {status {monitor_error 0}} {
    if {[llength $status] != 2 * [dict size $status]} { exit 1 }
    checked_fields $status {
        generic_status_enabled_state 1
    } {generic_status_last_error generic_status_status_reason generic_status_disabled_parent_type generic_status_availability_state}
    set last_error [dict get $status generic_status_last_error]
    if {(!$monitor_error && $last_error ne {}) || [string length $last_error] > 512} { exit 1 }
    if {[dict get $status generic_status_availability_state] ni {0 1 2 3 4}} { exit 1 }
}
proc check_ipv4 {address} {
    set octets [split $address .]
    if {[llength $octets] != 4} { exit 1 }
    foreach octet $octets {
        if {![regexp {^(0|[1-9][0-9]{0,2})$} $octet] || $octet > 255} { exit 1 }
    }
}
proc node_create {node object transaction} {
    set address [dict get $node node_address_addr]
    check_ipv4 $address
    set folder [file dirname $object]
    set partition [lindex [split $object /] 1]
    set node_defaults {
        node_address_strict_app_updates 0 node_address_app_id {} node_address_monitor_rule {}
        node_address_new_session_enable 2 node_address_monitor_state 0 node_address_delay_timeout 0
        node_address_rate_limit 0 node_address_dynamic_ratio 1 node_address_ratio 1
        node_address_conn_limit 0 node_address_autoscale 0 node_address_ephemeral 0
        node_address_fqdn_up_interval 3600 node_address_fqdn_down_interval 5 node_address_fqdn_addr_type 0
        node_address_fqdn {} node_address_traffic_acceleration_status 0 node_address_description {}
    }
    foreach {key value} [list name $object leaf_name [file tail $object] folder_name $folder partition_id $partition \
                              transaction_id $transaction addr $address] {
        dict set node_defaults node_address_$key $value
    }
    checked_fields $node $node_defaults {node_address_object_id node_address_status}
    native_identifiers node_address $node
    enabled_status [dict get $node node_address_status]
    puts "object node $object"
    puts "create-ipv4-node $address"
}
proc checked_pool_member {member object node_name address port transaction} {
    set folder [file dirname $object]
    set partition [lindex [split $object /] 1]
    set member_defaults {
        pool_member_strict_app_updates 0 pool_member_app_id {} pool_member_pva_id 0
        pool_member_inherit_profile 1 pool_member_profile_cnt 0 pool_member_update_status 0
        pool_member_monitor_rule {} pool_member_session_status 1 pool_member_new_session_enable 3
        pool_member_delay_timeout 0
        pool_member_rate_limit 0 pool_member_dynamic_ratio 1 pool_member_priority 0 pool_member_weight 0
        pool_member_ratio 1 pool_member_conn_limit 0 pool_member_autoscale 0 pool_member_ephemeral 0
        pool_member_fqdn {} pool_member_traffic_acceleration_status 0 pool_member_description {}
    }
    foreach {key value} [list pool_name $object node_name $node_name leaf_name [file tail $object] \
                              folder_name $folder partition_id $partition transaction_id $transaction \
                              addr $address port $port] {
        dict set member_defaults pool_member_$key $value
    }
    checked_fields $member $member_defaults {
        pool_member_object_id pool_member_status pool_member_monitor_status pool_member_monitor_state
    }
    set monitor_state [dict get $member pool_member_monitor_state]
    if {$monitor_state ni {1 19} || [dict get $member pool_member_monitor_status] ne $monitor_state} { exit 1 }
    native_identifiers pool_member $member
    # A member can already be in monitor evaluation when its create reaches
    # the cache. Status 19 carries an operational diagnostic, not a setting.
    enabled_status [dict get $member pool_member_status] [expr {$monitor_state eq {19}}]
}
proc pool_member_create {pool node member object} {
    set monitor [dict get $pool pool_monitor_rule]
    if {![regexp {^/[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)+$} $monitor]} { exit 1 }
    set transaction [dict get $pool pool_transaction_id]
    set address [dict get $node node_address_addr]
    check_ipv4 $address
    set port [dict get $member pool_member_port]
    if {![regexp {^[1-9][0-9]{0,4}$} $port] || $port > 65535} { exit 1 }
    set node_name [file dirname $object]/$address
    checked_pool_member $member $object $node_name $address $port $transaction
    lassign [pool_create $pool $object $monitor] description mode
    puts "object pool $object"
    puts "create-member-pool $description $mode $monitor $node_name $address $port"
    node_create $node $node_name $transaction
}
proc existing_nodes_pool_create {pool members object} {
    if {[llength $members] != 2} { exit 1 }
    set folder [file dirname $object]
    set monitor [dict get $pool pool_monitor_rule]
    if {[file dirname $monitor] ne $folder || ![regexp {^[A-Za-z0-9_.-]+$} [file tail $monitor]]} { exit 1 }
    set transaction [dict get $pool pool_transaction_id]
    set seen [dict create]
    set endpoints {}
    foreach member $members {
        set node [dict get $member pool_member_node_name]
        if {[file dirname $node] ne $folder || ![regexp {^[A-Za-z][A-Za-z0-9_.-]*$} [file tail $node]]} { exit 1 }
        set address [dict get $member pool_member_addr]
        check_ipv4 $address
        set port [dict get $member pool_member_port]
        if {![regexp {^[1-9][0-9]{0,4}$} $port] || $port > 65535 || [dict exists $seen [list $node $port]]} { exit 1 }
        checked_pool_member $member $object $node $address $port $transaction
        dict set seen [list $node $port] 1
        lappend endpoints $node $port $address
    }
    lassign [pool_create $pool $object $monitor [llength $members]] description mode
    puts "object pool $object"
    puts "create-existing-nodes-pool $description $mode $monitor [join $endpoints { }]"
}
proc transaction_create {count} {
    set members {}
    for {set index 0} {$index < $count} {incr index} {
        lassign [native_fields create] kind fields
        if {$kind eq {pool_member}} {
            lappend members $fields
            continue
        }
        if {[info exists roots($kind)]} { exit 1 }
        set roots($kind) $fields
    }
    set root [expr {[info exists roots(pool)] ? "pool" : "node_address"}]
    set object [dict get $roots($root) ${root}_name]
    set transaction [dict get $roots($root) ${root}_transaction_id]
    if {![regexp {^/[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)+$} $object]} { exit 1 }
    set kinds [lsort [array names roots]]
    switch -exact -- $kinds {
        {pool} -
        {class_string_item pool value_list} {
            if {[llength $members] == 0} {
                empty_pool_create $roots(pool) $object
            } else {
                existing_nodes_pool_create $roots(pool) $members $object
            }
        }
        {class_string_item node_address value_list} {
            if {[llength $members] != 0} { exit 1 }
            node_create $roots(node_address) $object $transaction
        }
        {node_address pool} {
            if {[llength $members] != 1} { exit 1 }
            pool_member_create $roots(pool) $roots(node_address) [lindex $members 0] $object
        }
        default { exit 1 }
    }
    if {[info exists roots(value_list)]} {
        transaction_fence_create $object $transaction $roots(value_list) $roots(class_string_item)
    }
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
proc ssl_profile_create {count} {
    for {set index 0} {$index < $count} {incr index} {
        lassign [native_fields ssl-create] kind fields
        if {[info exists roots($kind)]} { exit 1 }
        set roots($kind) $fields
    }
    set kinds [lsort [array names roots]]
    if {$kinds ni {{clientssl_certkeychain profile_clientssl} {class_string_item clientssl_certkeychain profile_clientssl value_list}}} { exit 1 }
    set profile $roots(profile_clientssl)
    set chain $roots(clientssl_certkeychain)
    set object [dict get $profile profile_clientssl_name]
    set group [dict get $profile profile_clientssl_cipher_group]
    set cert [dict get $chain clientssl_certkeychain_cert]
    set key [dict get $chain clientssl_certkeychain_key]
    set label [dict get $chain clientssl_certkeychain_name]
    foreach name [list $object $group $cert $key] {
        if {![regexp {^/[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)+$} $name]} { exit 1 }
    }
    if {![regexp {^[A-Za-z0-9_-]+$} $label]} { exit 1 }
    set profile_fixed {
        profile_clientssl_default_name /Common/clientssl profile_clientssl_app_id {}
        profile_clientssl_strict_app_updates 0 profile_clientssl_inherit_ca_certkeychain 1
        profile_clientssl_inherit_certkeychain 0 profile_clientssl_peer_cert_mode 0
        profile_clientssl_options 42031360 profile_clientssl_ciphers {} profile_clientssl_config_source 0
    }
    # The REST transaction repeats both identity references on the parent.
    # An unreviewed alternate certificate or key must never be overlooked.
    if {[info exists roots(value_list)]} {
        dict set profile_fixed profile_clientssl_cert $cert
        dict set profile_fixed profile_clientssl_key $key
    }
    checked_fields $profile $profile_fixed {profile_clientssl_name profile_clientssl_cipher_group}
    set fixed {
        clientssl_certkeychain_strict_app_updates 0 clientssl_certkeychain_app_id {}
        clientssl_certkeychain_ocsp_stpl_params {} clientssl_certkeychain_chain {}
        clientssl_certkeychain_passphrase *** clientssl_certkeychain_usage_type 0 clientssl_certkeychain_ck_type 0
    }
    dict set fixed clientssl_certkeychain_clientssl $object
    dict set fixed clientssl_certkeychain_folder_name [file dirname $object]
    dict set fixed clientssl_certkeychain_leaf_name [file tail $object]
    dict set fixed clientssl_certkeychain_partition_id [lindex [split $object /] 1]
    checked_fields $chain $fixed {
        clientssl_certkeychain_name clientssl_certkeychain_cert clientssl_certkeychain_key
        clientssl_certkeychain_object_id clientssl_certkeychain_transaction_id
    }
    native_identifiers clientssl_certkeychain $chain
    puts "object client-ssl $object"
    puts "create-client-ssl $group $label $cert $key"
    if {[info exists roots(value_list)]} {
        transaction_fence_create $object [dict get $chain clientssl_certkeychain_transaction_id] $roots(value_list) $roots(class_string_item)
    }
}
proc policy_scope_fields {kind partition folder leaf} {
    return [dict create \
        ${kind}_folder_name $folder ${kind}_leaf_name $leaf ${kind}_partition_id $partition \
        ${kind}_strict_app_updates 0 ${kind}_app_id {}]
}
proc read_waf_roots {mode count destination} {
    upvar 1 $destination roots
    for {set index 0} {$index < $count} {incr index} {
        lassign [native_fields $mode] kind fields
        if {[info exists roots($kind)]} { exit 1 }
        set roots($kind) $fields
        native_identifiers $kind $fields
    }
}
proc checked_waf_policy {source object status child_transaction} {
    upvar 1 $source roots
    set base $roots(policy_base)
    set rule $roots(policy_rule)
    set action $roots(policy_action)
    set rule_name [dict get $rule policy_rule_name]
    set waf [dict get $action policy_action_policy]
    set draft_folder [file dirname $object]
    set partition [lindex [split $object /] 1]
    set leaf [file tail $object]
    if {[dict get $base policy_base_name] ne $object
        || ![regexp {^[A-Za-z0-9_-]+$} $rule_name]
        || ![regexp {^/[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)+$} $waf]
        || [lsearch -exact [split $waf /] .] >= 0
        || [lsearch -exact [split $waf /] ..] >= 0
        || ![regexp {^[0-9]{1,12}$} [dict get $base policy_base_last_modified]]} { exit 1 }
    set base_fixed [dict merge [policy_scope_fields policy_base $partition $draft_folder $leaf] {
        policy_base_controls { 5 } policy_base_requires { 1 }
        policy_base_as_legacy 0 policy_base_create_draft 0 policy_base_options 0 policy_base_hints 0
        policy_base_config_source 0 policy_base_strategy /Common/first-match
        policy_base_published_copy {} policy_base_draft_copy {} policy_base_copy_from {}
        policy_base_description {} policy_base_condition_cnt 0 policy_base_action_cnt 0
        policy_base_rule_cnt 0
    }]
    dict set base_fixed policy_base_status $status
    checked_fields $base $base_fixed {
        policy_base_name policy_base_transaction_id policy_base_last_modified policy_base_object_id
    }
    set rule_fixed [dict merge [policy_scope_fields policy_rule $partition $draft_folder $leaf] {
        policy_rule_condition_cnt 0 policy_rule_action_cnt 0 policy_rule_ordinal 0 policy_rule_description {}
    }]
    dict set rule_fixed policy_rule_policy_name $object
    dict set rule_fixed policy_rule_transaction_id $child_transaction
    checked_fields $rule $rule_fixed {policy_rule_name policy_rule_object_id}
    set action_fixed [dict merge [policy_scope_fields policy_action $partition $draft_folder $leaf] {
        policy_action_action 9 policy_action_target 23 policy_action_tmm_event 13
    }]
    foreach name {
        action_id category_id application_id flowid ssl_session_id defer auto_mode pin expiry_secs
        timeout len offset vlan_id code status port
    } { dict set action_fixed policy_action_$name 0 }
    foreach name {
        netmask ip_address priority facility message protocol category application internal_virtual_server
        virtual_server vlan rateclass nexthop snatpool snat node member clone_pool fallback_pool pool uie
        expression cookie script from_profile profile password username text ifile content query_string
        location expiry domain host scheme extension path value key name
    } { dict set action_fixed policy_action_$name {} }
    dict set action_fixed policy_action_policy_name $object
    dict set action_fixed policy_action_rule_name $rule_name
    dict set action_fixed policy_action_transaction_id $child_transaction
    checked_fields $action $action_fixed {policy_action_policy policy_action_object_id}
    return [list $rule_name $waf]
}
proc checked_bridge_draft {source group} {
    upvar 1 $source roots
    set kinds [lsort [array names roots]]
    if {$kinds ni {
        {folder policy_action policy_base policy_rule}
        {class_string_item policy_action policy_base policy_rule value_list}
        {class_string_item folder policy_action policy_base policy_rule value_list}
    }} { exit 1 }
    set base $roots(policy_base)
    set object [dict get $base policy_base_name]
    if {![regexp {^/([A-Za-z0-9_-]+)/Drafts/([A-Za-z0-9_-]+)$} $object all partition leaf]} { exit 1 }
    set draft_folder [file dirname $object]
    set transaction [dict get $base policy_base_transaction_id]
    if {[info exists roots(folder)]} {
        set folder $roots(folder)
        if {![regexp {^[0-9]{1,20}$} [dict get $folder folder_parent_oid]]} { exit 1 }
        set folder_fixed {
            folder_app_id {} folder_strict_app_updates 0 folder_folder_name {} folder_leaf_name {}
            folder_description {} folder_inherited_traffic_group 1 folder_traffic_group /Common/traffic-group-local-only
            folder_inherited_devicegroup 1 folder_hidden 0 folder_no_ref_check 0
        }
        dict set folder_fixed folder_name $draft_folder
        dict set folder_fixed folder_devicegroup $group
        dict set folder_fixed folder_transaction_id $transaction
        checked_fields $folder $folder_fixed {folder_parent_oid folder_object_id}
    }
    lassign [checked_waf_policy roots $object 2 $transaction] rule_name waf
    return [list $object $draft_folder $rule_name $waf $transaction]
}
proc bridge_fence {source draft transaction emit} {
    upvar 1 $source roots
    if {[info exists roots(value_list)]} {
        set published [file join [file dirname [file dirname $draft]] [file tail $draft]]
        transaction_fence_create $published $transaction $roots(value_list) $roots(class_string_item) $emit
    }
}
proc waf_draft_create {group count} {
    read_waf_roots waf-draft $count roots
    lassign [checked_bridge_draft roots $group] object draft_folder rule_name waf transaction
    puts "object waf-draft $object"
    puts "create-waf-draft $rule_name $waf"
    if {[info exists roots(folder)]} {
        puts "object draft-folder $draft_folder"
        puts "create-draft-folder $group"
    }
    bridge_fence roots $object $transaction 1
}
proc waf_publish {group count pending_count} {
    read_waf_roots waf-draft $count prior
    lassign [checked_bridge_draft prior $group] draft draft_folder rule_name waf draft_transaction
    bridge_fence prior $draft $draft_transaction 0
    for {set index 0} {$index < $pending_count} {incr index} {
        lassign [native_fields waf-publication] kind fields verb
        set family published
        if {$kind in {value_list class_string_item}} {
            set family fence
        } elseif {$verb eq {obj_delete_if}} {
            set family removed
        }
        if {[info exists ${family}($kind)]} { exit 1 }
        set ${family}($kind) $fields
        native_identifiers $kind $fields
    }
    if {[lsort [array names removed]] ne {policy_action policy_base policy_rule}
        || [lsort [array names published]] ne {policy_action policy_base policy_rule}} { exit 1 }
    if {$pending_count == 8 && [lsort [array names fence]] ne {class_string_item value_list}} { exit 1 }
    set object [file join [file dirname $draft_folder] [file tail $draft]]
    set publication [dict get $published(policy_base) policy_base_transaction_id]
    if {$publication eq $draft_transaction} { exit 1 }
    lassign [checked_waf_policy published $object 3 $draft_transaction] published_rule published_waf
    if {$published_rule ne $rule_name || $published_waf ne $waf} { exit 1 }
    foreach {kind fields} {
        policy_base {name transaction_id app_id partition_id published_copy draft_copy copy_from strategy object_id}
        policy_rule {policy_name name transaction_id app_id partition_id ordinal object_id}
        policy_action {policy_name rule_name action_id transaction_id app_id partition_id fallback_pool pool action target object_id}
    } {
        set expected [dict create]
        foreach field $fields {
            set key ${kind}_$field
            dict set expected $key [dict get $prior($kind) $key]
        }
        if {$kind eq {policy_base}} { dict set expected policy_base_transaction_id $publication }
        checked_fields $removed($kind) $expected {}
    }
    puts "object waf-draft $draft"
    puts "remove-waf-draft $rule_name $waf"
    puts "object waf-published $object"
    puts "create-waf-published $rule_name $waf"
    if {$pending_count == 8} {
        transaction_fence_create $object $publication $fence(value_list) $fence(class_string_item)
    }
}
proc listener_scope {kind folder leaf transaction} {
    return [dict create \
        ${kind}_folder_name $folder ${kind}_leaf_name $leaf ${kind}_partition_id [file tail $folder] \
        ${kind}_transaction_id $transaction]
}
proc known_listener_status {status enabled} {
    if {[llength $status] != 10
        || [lsort [dict keys $status]] ne [list generic_status_availability_state generic_status_disabled_parent_type             generic_status_enabled_state generic_status_last_error generic_status_status_reason]
        || [dict get $status generic_status_availability_state] ne {3}
        || [dict get $status generic_status_enabled_state] ne $enabled
        || [dict get $status generic_status_last_error] ne {}
        || [string length [dict get $status generic_status_status_reason]] > 128
        || [string length [dict get $status generic_status_disabled_parent_type]] != 3} { exit 1 }
}
proc disabled_listener_create {count {emit 1}} {
    set profiles [dict create]
    for {set index 0} {$index < $count} {incr index} {
        lassign [native_fields disabled-listener] kind fields
        native_identifiers $kind $fields
        if {$kind eq {virtual_server_profile}} {
            set profile [dict get $fields virtual_server_profile_profile_name]
            if {[dict exists $profiles $profile]} { exit 1 }
            dict set profiles $profile $fields
        } else {
            if {[info exists roots($kind)]} { exit 1 }
            set roots($kind) $fields
        }
    }
    set expected_roots {virtual_address virtual_server virtual_server_policy}
    if {$count == 10} {
        set expected_roots [linsert $expected_roots 0 class_string_item value_list]
    }
    if {[lsort [array names roots]] ne $expected_roots || [dict size $profiles] != 5} { exit 1 }
    set listener $roots(virtual_server)
    set virtual_address $roots(virtual_address)
    set policy $roots(virtual_server_policy)
    set object [dict get $listener virtual_server_name]
    set address [dict get $virtual_address virtual_address_name]
    set pool [dict get $listener virtual_server_default_pool]
    set route [dict get $policy virtual_server_policy_policy_name]
    set ip [dict get $virtual_address virtual_address_addr]
    set transaction [dict get $listener virtual_server_transaction_id]
    set traffic_group /Common/traffic-group-1
    foreach name [list $object $address $pool $route] {
        if {![regexp {^/[A-Za-z0-9_-]+/[A-Za-z0-9_.-]+$} $name]
            || [file tail $name] in {. ..}} { exit 1 }
    }
    set folder [file dirname $object]
    set leaf [file tail $object]
    if {$address ne "$folder/$ip" || ![regexp {^[0-9]{1,3}([.][0-9]{1,3}){3}$} $ip]} { exit 1 }
    known_listener_status [dict get $virtual_address virtual_address_status] 1
    known_listener_status [dict get $listener virtual_server_status] 2
    set address_fixed [dict merge [listener_scope virtual_address $folder $ip $transaction] {
        virtual_address_app_id {} virtual_address_description {} virtual_address_server 1
        virtual_address_auto_delete 1 virtual_address_unit_id 1 virtual_address_is_floating 1
        virtual_address_available_all 3 virtual_address_available_any 3 virtual_address_wildmask 255.255.255.255
        virtual_address_hidden 1 virtual_address_icmp_echo_enabled 1 virtual_address_arp_enabled 1
        virtual_address_enabled 1
    }]
    dict set address_fixed virtual_address_traffic_group $traffic_group
    dict set address_fixed virtual_address_name $address
    dict set address_fixed virtual_address_addr $ip
    foreach name {
        strict_app_updates inherited_traffic_group sf_flags update_status route_advertisement ra_option
        network spanning conn_limit
    } { dict set address_fixed virtual_address_$name 0 }
    checked_fields $virtual_address $address_fixed {virtual_address_object_id virtual_address_status}
    set listener_fixed [dict merge [listener_scope virtual_server $folder $leaf $transaction] {
        virtual_server_ip_proto 6 virtual_server_port 443 virtual_server_wildmask 255.255.255.255
        virtual_server_contribute_to_va_status 1 virtual_server_src_addr 0.0.0.0
        virtual_server_syncookie_status 2 virtual_server_actual_pva_accel 2 virtual_server_profile_cnt 5
        virtual_server_cmp_enabled 1 virtual_server_max_bandwidth 4294967295
        virtual_server_translate_port 1 virtual_server_translate_addr 1
    }]
    dict set listener_fixed virtual_server_name $object
    dict set listener_fixed virtual_server_va_name $address
    dict set listener_fixed virtual_server_addr $ip
    dict set listener_fixed virtual_server_default_pool $pool
    foreach name {
        strict_app_updates listed_enabled_vlans action_on_service_down update_status gtm_score syncookie_module_status
        pva_id tclass_count serverssl_use_sni cmp_enable_mode source_address_translation_type type auto_lasthop
        srcport lsn64_hairpin nat64 use_rtdom_nat_policy use_device_nat_policy auto_discovery sf_flags
        mam_app_tunnel_enabled rate_limit_dst_mask rate_limit_src_mask rate_limit_mode rate_limit
        eviction_protected conn_limit enabled traffic_acceleration_status
    } { dict set listener_fixed virtual_server_$name 0 }
    foreach name {
        app_id pua_config_name transparent_nexthop copy_from traffic_matching_criteria_name fallback_persist
        lasthop_pool_name cmp_hint source_address_translation_pool nat_policy service_policy
        per_flow_request_access_policy bwcclass rclass eviction_policy ltm_urlcat_policy fw_dwbl_policy
        fw_staged_policy fw_enforced_policy description
    } { dict set listener_fixed virtual_server_$name {} }
    foreach name {virtual_server_modified_time virtual_server_creation_time} {
        if {![regexp {^[0-9]{1,12}$} [dict get $listener $name]]} { exit 1 }
    }
    checked_fields $listener $listener_fixed {
        virtual_server_modified_time virtual_server_creation_time virtual_server_object_id virtual_server_status
    }
    set tls {}
    set asm {}
    dict for {name profile} $profiles {
        set type [dict get $profile virtual_server_profile_profile_type]
        set context 0
        switch -exact -- $type {
            5 { if {$name ne {/Common/tcp}} { exit 1 } }
            1 { if {$name ne {/Common/http}} { exit 1 } }
            77 { if {$name ne {/Common/websecurity}} { exit 1 } }
            3 {
                if {$tls ne {} || ![regexp {^/[A-Za-z0-9_-]+/[A-Za-z0-9_-]+$} $name]} { exit 1 }
                set tls $name
                set context 1
            }
            92 {
                if {$asm ne {} || ![regexp {^/[A-Za-z0-9_-]+/ASM_[A-Za-z0-9_-]+$} $name]} { exit 1 }
                set asm $name
            }
            default { exit 1 }
        }
        set fixed [listener_scope virtual_server_profile $folder $leaf $transaction]
        dict set fixed virtual_server_profile_vs_name $object
        dict set fixed virtual_server_profile_profile_context $context
        checked_fields $profile $fixed {
            virtual_server_profile_profile_name virtual_server_profile_profile_type virtual_server_profile_object_id
        }
    }
    if {$tls eq {} || $asm eq {}} { exit 1 }
    set policy_fixed [listener_scope virtual_server_policy $folder $leaf $transaction]
    dict set policy_fixed virtual_server_policy_vs_name $object
    checked_fields $policy $policy_fixed {virtual_server_policy_policy_name virtual_server_policy_object_id}
    if {$emit} {
        puts "object disabled-listener $object"
        puts "create-disabled-listener $ip $pool $route $tls $asm"
        puts "object floating-address $address"
        puts "create-floating-address $ip $traffic_group"
    }
    if {$count == 10} {
        transaction_fence_create $object $transaction $roots(value_list) $roots(class_string_item) $emit
    }
    return $listener
}
proc listener_activation {count pending_count} {
    set previous [disabled_listener_create $count 0]
    for {set index 0} {$index < $pending_count} {incr index} {
        lassign [native_fields listener-activation] kind fields
        if {[info exists roots($kind)]} { exit 1 }
        set roots($kind) $fields
        native_identifiers $kind $fields
    }
    set kinds [lsort [array names roots]]
    if {($pending_count == 1 && $kinds ne {virtual_server})
        || ($pending_count == 3 && $kinds ne {class_string_item value_list virtual_server})} { exit 1 }
    set pending $roots(virtual_server)
    known_listener_status [dict get $pending virtual_server_status] 1
    set transaction [dict get $pending virtual_server_transaction_id]
    set modified [dict get $pending virtual_server_modified_time]
    if {$transaction eq [dict get $previous virtual_server_transaction_id]
        || ![regexp {^[0-9]{1,12}$} $modified]
        || $modified < [dict get $previous virtual_server_modified_time]} { exit 1 }
    set expected $previous
    dict set expected virtual_server_modified_time $modified
    dict set expected virtual_server_enabled 1
    dict set expected virtual_server_transaction_id $transaction
    dict set expected virtual_server_status [dict get $pending virtual_server_status]
    checked_fields $pending $expected {}
    set object [dict get $pending virtual_server_name]
    puts "object listener-activation $object"
    emit_change enabled disabled enabled
    if {$pending_count == 3} {
        transaction_fence_create $object $transaction $roots(value_list) $roots(class_string_item)
    }
}
if {[gets stdin count] < 1} { exit 1 }
if {[llength $argv] == 2 && [lindex $argv 0] eq {waf-draft} && $count in {-4 -5 -6}} {
    waf_draft_create [lindex $argv 1] [expr {-$count}]
    exit 0
}
if {[llength $argv] == 3 && [lindex $argv 0] eq {waf-publish} && $count in {4 5 6}} {
    set pending_count [lindex $argv 2]
    if {$pending_count ni {6 8}} { exit 1 }
    waf_publish [lindex $argv 1] $count $pending_count
    exit 0
}
if {[llength $argv] == 2 && [lindex $argv 0] eq {listener-activation} && $count in {8 10}} {
    set pending_count [lindex $argv 1]
    if {$pending_count ni {1 3}} { exit 1 }
    listener_activation $count $pending_count
    exit 0
}
if {$argv eq {disabled-listener} && $count in {-8 -10}} {
    disabled_listener_create [expr {-$count}]
    exit 0
}
if {[llength $argv] != 0 || $count ni {-9 -7 -5 -4 -3 -2 -1 1 2}} { exit 1 }
if {$count == -1} {
    set records [record_set 1 create]
    lassign [lindex [dict keys $records] 0] kind object
    set fields [dict get $records [list $kind $object]]
    switch -exact -- $kind {
        pool { empty_pool_create $fields $object }
        node_address { node_create $fields $object [dict get $fields node_address_transaction_id] }
        default { exit 1 }
    }
    exit 0
}
if {$count in {-5 -3}} {
    transaction_create [expr {-$count}]
    exit 0
}
if {$count in {-4 -2}} {
    ssl_profile_create [expr {-$count}]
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


def native_fields(before, after, scope=()):
    read_end, write_end = os.pipe()
    try:
        with os.fdopen(write_end, "wb") as program:
            program.write(NATIVE_CHANGES)
        inputs = [entry.encode("utf-8") for entry in before + after]
        if any(len(entry) > 4096 for entry in inputs):
            return None
        data = str(len(before) or -len(after)).encode("ascii") + b"\n"
        data += b"".join(str(len(entry)).encode("ascii") + b"\n" + entry for entry in inputs)
        arguments = (*scope, str(len(after))) if scope[:1] in (("waf-publish",), ("listener-activation",)) else scope
        with open("/dev/null", "wb") as diagnostics:
            interpreter = subprocess.Popen(
                ["/bin/tclsh", "/dev/fd/" + str(read_end), *arguments],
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
            elif record[0] == "create-member-pool" and len(record) == 7 and not before and len(records) == 1:
                description, mode, monitor, node, address, port = record[1:]
                sha = lambda value: hashlib.sha256(value).digest()
                contents = (bytes.fromhex(description), mode.encode("ascii"), monitor.encode("ascii"), node.encode("ascii"))
                material = b"estate-reviewed-single-member-pool-v1" + b"".join(sha(value) for value in contents)
                material += ipaddress.IPv4Address(address).packed + int(port).to_bytes(2, "big")
                records[-1]["changes"].append(dict(field="single-member-pool", before=None, after=list(sha(material))))
            elif record[0] == "create-existing-nodes-pool" and len(record) == 10 and not before and len(records) == 1:
                description, mode, monitor = record[1:4]
                endpoints = sorted((node, int(port), ipaddress.IPv4Address(address))
                                   for node, port, address in zip(record[4::3], record[5::3], record[6::3]))
                sha = lambda value: hashlib.sha256(value).digest()
                contents = (bytes.fromhex(description), mode.encode("ascii"), monitor.encode("ascii"))
                material = b"estate-reviewed-existing-nodes-pool-v1" + b"".join(sha(value) for value in contents)
                for node, port, address in endpoints:
                    material += sha(node.encode("ascii")) + port.to_bytes(2, "big") + address.packed
                records[-1]["changes"].append(dict(field="existing-nodes-pool", before=None, after=list(sha(material))))
            elif record[0] == "create-ipv4-node" and len(record) == 2 and not before:
                material = b"estate-reviewed-generated-ipv4-node-v1" + ipaddress.IPv4Address(record[1]).packed
                records[-1]["changes"].append(dict(field="static-ipv4-node", before=None, after=list(hashlib.sha256(material).digest())))
            elif record[0] == "create-client-ssl" and len(record) == 5 and not before and len(records) == 1:
                group, label, cert, key = record[1:]
                sha = lambda value: hashlib.sha256(value).digest()
                material = b"estate-reviewed-client-ssl-profile-v1" + b"".join(sha(value.encode("ascii")) for value in (group, label, cert, key))
                records[-1]["changes"].append(dict(field="client-ssl-profile", before=None, after=list(sha(material))))
                records[-1]["tls_chain"] = (label, cert, key)
            elif record[0] == "create-waf-draft" and len(record) == 3 and not before and len(records) == 1:
                rule, waf = record[1:]
                sha = lambda value: hashlib.sha256(value).digest()
                material = b"estate-reviewed-waf-draft-v1" + sha(rule.encode("ascii")) + sha(waf.encode("ascii"))
                records[-1]["changes"].append(dict(field="waf-draft", before=None, after=list(sha(material))))
            elif record[0] in ("remove-waf-draft", "create-waf-published") and len(record) == 3 and scope[:1] == ("waf-publish",):
                rule, waf = record[1:]
                sha = lambda value: hashlib.sha256(value).digest()
                removed = record[0] == "remove-waf-draft"
                domain = b"estate-reviewed-waf-draft-v1" if removed else b"estate-reviewed-waf-published-v1"
                value = list(sha(domain + sha(rule.encode("ascii")) + sha(waf.encode("ascii"))))
                records[-1]["changes"].append(dict(
                    field="waf-draft" if removed else "waf-published",
                    before=value if removed else None,
                    after=None if removed else value,
                ))
            elif record[0] == "create-draft-folder" and len(record) == 2 and not before and len(records) == 2:
                material = b"estate-reviewed-policy-draft-folder-v1" + record[1].encode("ascii")
                records[-1]["changes"].append(dict(field="draft-folder", before=None, after=list(hashlib.sha256(material).digest())))
            elif record[0] == "create-disabled-listener" and len(record) == 6 and scope == ("disabled-listener",):
                address, *references = record[1:]
                sha = lambda value: hashlib.sha256(value).digest()
                material = b"estate-reviewed-disabled-https-listener-v1" + ipaddress.IPv4Address(address).packed
                material += b"".join(sha(value.encode("ascii")) for value in references)
                records[-1]["changes"].append(dict(field="disabled-listener", before=None, after=list(sha(material))))
            elif record[0] == "create-floating-address" and len(record) == 3 and scope == ("disabled-listener",):
                address, group = record[1:]
                sha = lambda value: hashlib.sha256(value).digest()
                material = b"estate-reviewed-floating-listener-address-v1" + ipaddress.IPv4Address(address).packed
                material += sha(group.encode("ascii"))
                records[-1]["changes"].append(dict(field="floating-address", before=None, after=list(sha(material))))
            elif record[0] == "create-fence" and len(record) == 3 and (
                not before and len(after) in (3, 4, 5, 6, 9, 10)
                or scope[:1] == ("waf-publish",) and len(after) == 8
                or scope == ("listener-activation",) and len(after) == 3
            ):
                attempt, run = record[1:]
                sha = lambda value: hashlib.sha256(value).digest()
                material = b"estate-reviewed-native-fence-v1" + sha(bytes.fromhex(attempt)) + sha(bytes.fromhex(run))
                records[-1]["changes"].append(dict(field="transaction-fence", before=None, after=list(sha(material))))
            else:
                return None
        if not all(item["changes"] for item in records):
            return None
        if scope == ("listener-activation",):
            kinds = [item["kind"] for item in records]
            if len(after) == 1 and kinds == ["listener-activation"]:
                return records
            if len(after) == 3 and kinds == ["listener-activation", "fence"]:
                return records if fence_matches(records[0]["object"], "virtual", records[1]["object"]) else None
            return None
        if scope[:1] == ("waf-publish",):
            kinds = [item["kind"] for item in records]
            if len(after) == 6 and kinds == ["waf-draft", "waf-published"]:
                return records
            if len(after) == 8 and kinds == ["waf-draft", "waf-published", "fence"]:
                return records if fence_matches(records[1]["object"], "policy", records[2]["object"]) else None
            return None
        if before:
            return records if len(records) == len(after) else None
        expected = {
            1: (("pool",), ("node",)),
            2: (("client-ssl",),),
            3: (("pool", "fence"), ("pool", "node"), ("node", "fence"), ("pool",)),
            4: (("client-ssl", "fence"), ("waf-draft", "draft-folder")),
            5: (("pool", "fence"), ("waf-draft", "fence")),
            6: (("waf-draft", "draft-folder", "fence"),),
            7: (("monitor",),),
            8: (("disabled-listener", "floating-address"),),
            9: (("monitor", "fence"),),
            10: (("disabled-listener", "floating-address", "fence"),),
        }
        kinds = tuple(item["kind"] for item in records)
        if kinds not in expected.get(len(after), ()):
            return None
        if kinds[-1] == "fence":
            resource, fence = records[0], records[-1]
            native_kind = {
                "monitor": "monitor http", "pool": "pool", "node": "node",
                "client-ssl": "profile client-ssl", "disabled-listener": "virtual",
                "waf-draft": "policy",
            }[resource["kind"]]
            object_name = resource["object"]
            if resource["kind"] == "waf-draft":
                object_name = object_name.replace("/Drafts/", "/", 1)
            if not fence_matches(object_name, native_kind, fence["object"]):
                return None
        return records
    finally:
        os.close(read_end)


def fence_matches(object_name, kind, fence):
    label = "ltm " + kind + " " + object_name
    prefix = "bigip_fence_" + hashlib.sha256(label.encode()).hexdigest()[:12] + "_"
    return fence.rsplit("/", 1)[-1].startswith(prefix)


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


def tls_chain_has_no_passphrase(name, chain):
    if not re.fullmatch(r"/[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)+", name):
        return False
    if any(segment in (".", "..") for segment in name.split("/")):
        return False
    content = read_command("list /ltm profile client-ssl " + name + " cert-key-chain")
    header = re.match(br"^ltm profile client-ssl ([A-Za-z0-9_./-]+) \{\n", content)
    if header is None or header[1].lstrip(b"/") != name.encode("ascii").lstrip(b"/"):
        return False
    label, cert, key = (part.encode("ascii") for part in chain)
    rows = re.findall(br"(?m)^        ([A-Za-z0-9_-]+) \{\n((?: +[^\n]*\n)*)        \}$", content)
    if len(rows) != 1 or rows[0][0] != label:
        return False
    fields = rows[0][1].splitlines()
    for field, expected in ((b"cert", cert), (b"key", key), (b"passphrase", b"none")):
        prefix = b"            " + field + b" "
        values = [line[len(prefix):] for line in fields if line.startswith(prefix)]
        if values != [expected] and not (expected.startswith(b"/Common/") and values == [expected[8:]]):
            return False
    return True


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
    if len(before_messages) in (8, 10) and len(after_messages) in (1, 3) and has(b"type sync-failover") and has(b"network-failover enabled"):
        activated = native_fields(before_messages, after_messages, ("listener-activation",))
        if activated is not None:
            return activated
    if len(after_messages) == 1 and after_messages[0].split(None, 1)[:1] == ["create"]:
        # A full predecessor leaves no incremental message for that commit.
        # An own create plus the exact baseline header proves prior absence.
        return native_fields([], after_messages)
    if len(after_messages) in (8, 10) and has(b"type sync-failover") and has(b"network-failover enabled"):
        listener = native_fields([], after_messages, ("disabled-listener",))
        if listener is not None:
            return listener
    if len(before_messages) in (4, 5, 6) and len(after_messages) in (6, 8):
        published = native_fields(before_messages, after_messages, ("waf-publish", group))
        if published is not None:
            return published
    if len(after_messages) in (7, 9):
        created = native_fields([], after_messages)
        if created is not None and monitor_has_no_credentials(created[0]["object"]):
            return created
        return None
    if len(after_messages) in (2, 4):
        created = native_fields([], after_messages)
        if created is not None:
            if tls_chain_has_no_passphrase(created[0]["object"], created[0].pop("tls_chain")):
                return created
            return None
    if len(after_messages) in (4, 5, 6):
        draft = native_fields([], after_messages, ("waf-draft", group))
        if draft is not None:
            return draft
    if len(after_messages) in (3, 5):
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
