# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The commands of the kinds of the catalogue. `bigip-control-generate tcl` writes catalogue.tcl,
# which lists each module and its commands, and catalogue-<module>.tcl for each module. A module
# loads on first use of one of its commands, or with ::bigip::model::require.
#
# Each kind, such as ltm/pool, has an ensemble that reads an observation of a view, such as
# ::bigip::model::ltm::Pool. A command is a pure function on values:
#
#   set pool ::bigip::model::ltm::Pool
#   $pool load_balancing_mode $observation      ;# round-robin
#   $pool description $observation              ;# an empty string: not set, or null
#   $pool allow_nat $observation                ;# error bigip.view.not-loaded if not read
#   dict keys [$pool members $observation]      ;# each member, by name
#
# A database variable also has a value in the type that the range of the device gives. A switch is
# 1 or 0, and a value that the range does not permit is the text of the device:
#
#   set Db ::bigip::model::sys::Db
#   $Db value $observation                      ;# enable
#   $Db typed_value $observation                ;# 1
#   $Db is_outside_range $observation           ;# 0
#   dict get [$Db permits $observation] type    ;# words
#
# A kind that the library can manage also has an edit ensemble, such as
# ::bigip::model::ltm::PoolEdit, that changes one object through a transaction:
#
#   ::bigip::model::ltm::PoolEdit description $tx $key checkout
#   ::bigip::model::ltm::PoolEdit clear_description $tx $key
#   ::bigip::model::ltm::PoolEdit members $tx $key /Common/web1:80 ratio 5

namespace eval ::bigip::model {
    variable folder [file dirname [file normalize [info script]]]
    variable loaded {}
    # Each edit command: its subcommands, as {action id form part}.
    variable edits {}
}

source [file join $::bigip::model::folder catalogue.tcl]

# The first use of a command loads its module.
dict for {module commands} $::bigip::model::modules {
    foreach command $commands {
        set ::auto_index(::bigip::model::${module}::$command) [list ::bigip::model::require $module]
    }
}
unset -nocomplain module commands command

# The digest of the catalogue of the commands.
proc ::bigip::model::catalogue {} {
    variable catalogue
    return $catalogue
}

# The name of each module, such as ltm.
proc ::bigip::model::modules {} {
    variable modules
    return [dict keys $modules]
}

# Loads a module, and returns the full name of each of its commands.
proc ::bigip::model::require {module} {
    variable modules
    variable loaded
    variable folder
    if {![dict exists $modules $module]} {
        ::bigip::_invalid "the catalogue has no module $module"
    }
    if {$module ni $loaded} {
        uplevel #0 [list source [file join $folder catalogue-$module.tcl]]
        lappend loaded $module
    }
    return [lmap command [dict get $modules $module] {string cat ::bigip::model::${module}:: $command}]
}

# Each object of the kind of a command in a view, as a dictionary from its full name to its
# observation.
proc ::bigip::model::all_in {command view} {
    set kind [$command kind]
    set found {}
    dict for {key observation} [dict get $view objects] {
        if {[lindex $key 0] eq $kind} {
            dict set found [lindex $key 1] $observation
        }
    }
    return $found
}

# Builds the ensembles of one module, from the data of catalogue-<module>.tcl.
proc ::bigip::model::_build {module kinds} {
    variable edits
    namespace eval ::bigip::model::$module {}
    dict for {class spec} $kinds {
        set kind [dict get $spec kind]
        set command ::bigip::model::${module}::$class
        set fields [dict get $spec fields]
        set map [dict create \
            kind [list ::bigip::model::_constant $kind] \
            access [list ::bigip::model::_constant [dict get $spec access]] \
            fields [list ::bigip::model::_constant [dict keys $fields]] \
            key [list ::bigip::model::_key $kind $command] \
            name [list ::bigip::model::_name $kind $command] \
            field_state [list ::bigip::model::_field_state $kind $command]]
        # The commands of sys/db that no field has.
        if {$kind eq "sys/db"} {
            foreach {name field} {typed_value value typed_default default-value} {
                dict set map $name [list ::bigip::model::_typed $kind $command $field value]
            }
            dict set map is_outside_range [list ::bigip::model::_typed $kind $command value outside]
            dict set map is_default_outside_range [list ::bigip::model::_typed $kind $command default-value outside]
            dict set map permits [list ::bigip::model::_permits $kind $command]
        }
        set editable [expr {[dict get $spec access] eq "manage"}]
        set edit ${command}Edit
        set editMap [dict create kind [list ::bigip::model::_constant $kind]]
        dict for {name field} $fields {
            lassign $field id form canEdit clear part partEdit
            if {$form eq "parts"} {
                dict set map $name [list ::bigip::model::_parts $kind $command $part]
                if {$editable && $canEdit && $partEdit ne {}} {
                    dict set edits $edit $name [list parts $id $form $partEdit]
                    dict set editMap $name [list ::bigip::model::_edit $edit $name {}]
                }
                continue
            }
            dict set map $name [list ::bigip::model::_read $kind $command $id $form]
            if {$editable && $canEdit} {
                dict set edits $edit $name [list set $id $form {}]
                dict set edits $edit $clear [list clear $id $form {}]
                dict set editMap $name [list ::bigip::model::_edit $edit $name {}]
                dict set editMap $clear [list ::bigip::model::_edit $edit $clear {}]
            }
        }
        namespace eval ::bigip::model::$module [list namespace ensemble create \
            -command $command -map $map -prefixes 0]
        if {$editable} {
            dict set edits $edit {} [list kind $kind]
            namespace eval ::bigip::model::$module [list namespace ensemble create \
                -command $edit -map $editMap -prefixes 0]
        }
    }
}

proc ::bigip::model::_constant {value} {
    return $value
}

# An error of the binding for an argument.
proc ::bigip::model::_argument {message} {
    return -level 2 -code error -errorcode [list BIGIP INVALID bigip.tcl.argument [dict create \
        class invalid kind error code bigip.tcl.argument retry never delivery not-sent retryable 0]] $message
}

# Refuses an observation of another kind.
proc ::bigip::model::_check {kind command observation} {
    if {[catch {lindex [dict get $observation key] 0} found]} {
        _argument "$command reads an observation of $kind, as \$device load gives"
    }
    if {$found ne $kind} {
        _argument "$command reads $kind, not $found"
    }
}

proc ::bigip::model::_key {kind command observation} {
    _check $kind $command $observation
    return [dict get $observation key]
}

proc ::bigip::model::_name {kind command observation} {
    _check $kind $command $observation
    return [lindex [dict get $observation key] 1]
}

# The state of a field by its catalogue name, such as default-pool: known, null, unset, unread or
# opaque.
proc ::bigip::model::_field_state {kind command observation id} {
    _check $kind $command $observation
    if {![dict exists $observation fields $id state]} {
        return unread
    }
    return [dict get $observation fields $id state]
}

proc ::bigip::model::_not_loaded {kind id why} {
    return -level 2 -code error -errorcode [list BIGIP INVALID bigip.view.not-loaded [dict create \
        class invalid kind error code bigip.view.not-loaded retry refresh delivery not-sent retryable 0]] \
        "$kind $id: $why; load it with \$device load"
}

# The value of a field of an observation, in the form of the field.
proc ::bigip::model::_read {kind command id form observation} {
    _check $kind $command $observation
    if {![dict exists $observation fields $id]} {
        _not_loaded $kind $id "the load did not read it"
    }
    set field [dict get $observation fields $id]
    switch -- [dict get $field state] {
        known {}
        null - unset {return {}}
        opaque {_not_loaded $kind $id "its value is opaque"}
        default {_not_loaded $kind $id "the load did not read it"}
    }
    if {![dict exists $field value]} {return {}}
    set value [dict get $field value]
    set type [expr {[dict exists $field type] ? [dict get $field type] : "text"}]
    switch -- $form {
        flag {
            if {$type eq "flag"} {return [expr {$value ? 1 : 0}]}
            return [expr {[string tolower $value] in {true yes enabled enable}}]
        }
        integer {
            if {$type eq "flag"} {return [expr {$value ? 1 : 0}]}
            if {![string is entier -strict $value]} {
                _argument "$kind $id is not an integer: $value"
            }
            return $value
        }
        links {
            if {$type eq "list"} {return $value}
            if {$value in {{} none}} {return {}}
            return [list $value]
        }
        default {return $value}
    }
}

# The value or the default of a database variable, read with the range of the device.
proc ::bigip::model::_typed {kind command id member observation} {
    set text [_read $kind $command $id text $observation]
    set given [list $text]
    if {[_field_state $kind $command $observation $id] ne "known"} {
        set given {}
    }
    set range [_read $kind $command value-range text $observation]
    package require bigip::native 1.0
    return [dict get [::bigip::_adaptor variable $range $given] $member]
}

proc ::bigip::model::_permits {kind command observation} {
    set range [_read $kind $command value-range text $observation]
    package require bigip::native 1.0
    return [dict get [::bigip::_adaptor variable $range {}] permits]
}

# The parts of an observation of the kind of a part command, as a dictionary from each name to
# its observation.
proc ::bigip::model::_parts {kind command part observation} {
    _check $kind $command $observation
    set partKind [$part kind]
    set found {}
    dict for {name observed} [dict get $observation parts] {
        if {[lindex [dict get $observed key] 0] eq $partKind} {
            dict set found $name $observed
        }
    }
    return $found
}

# A value for a transaction, in the form of a field.
proc ::bigip::model::_value {form value} {
    switch -- $form {
        integer {
            if {![string is entier -strict $value]} {
                _argument "expected an integer: $value"
            }
            return [::bigip::value number $value]
        }
        flag {
            if {![string is boolean -strict $value]} {
                _argument "expected a Boolean: $value"
            }
            return [::bigip::value bool $value]
        }
        links {return [list @bigip/value [list 5 [lmap name $value {list 1 $name}]]]}
        default {return [::bigip::value text $value]}
    }
}

# One subcommand of an edit command. `path` is the path of a part, which is empty for the object
# of the key.
proc ::bigip::model::_edit {command sub path tx key args} {
    variable edits
    lassign [dict get $edits $command $sub] action id form part
    if {$path eq {}} {
        set kind [lindex [dict get $edits $command {}] 1]
        if {[catch {lindex $key 0} found] || $found ne $kind} {
            _argument "$command edits $kind, not the key $key"
        }
    }
    switch -- $action {
        set {
            if {[llength $args] != 1} {
                _argument "usage: $command $sub tx key value"
            }
            $tx set $key [list {*}$path $id] [_value $form [lindex $args 0]]
        }
        clear {
            if {[llength $args]} {
                _argument "usage: $command $sub tx key"
            }
            $tx clear $key [list {*}$path $id]
        }
        parts {
            if {[llength $args] < 2} {
                _argument "usage: $command $sub tx key name subcommand ?arg ...?"
            }
            set args [lassign $args name partSub]
            if {![dict exists $edits $part]} {
                auto_load $part
            }
            if {![dict exists $edits $part $partSub] || $partSub eq {}} {
                _argument "$part has no subcommand $partSub"
            }
            tailcall ::bigip::model::_edit $part $partSub [list {*}$path $id $name] $tx $key {*}$args
        }
    }
    return
}
