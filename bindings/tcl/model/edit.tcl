# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The typed edit of one object of a transaction.

# A monitor rule in which each monitor must succeed. A monitor is an object or a full path.
proc ::bigip::model::all_of {args} {
    if {![llength $args]} {::bigip::_invalid "a monitor rule needs a monitor"}
    return [join [lmap monitor $args {_target $monitor {}}] " and "]
}

# A monitor rule in which a minimum number of the monitors must succeed.
proc ::bigip::model::at_least {minimum args} {
    if {![string is entier -strict $minimum] || $minimum < 1 || $minimum > [llength $args]} {
        ::bigip::_invalid "a monitor rule cannot have a minimum of $minimum of [llength $args] monitors"
    }
    return "min $minimum of { [join [lmap monitor $args {_target $monitor {}}]] }"
}

# The full path of a target: an object, its ref or the path itself. An object of a kind that the field
# does not take is an error.
proc ::bigip::model::_target {value kinds} {
    set ref [_ref $value]
    if {$ref eq $value && !([llength $value] == 2 && [lindex $value 0] in $kinds)} {return $value}
    if {[llength $kinds] && [lindex $ref 0] ni $kinds} {
        ::bigip::_invalid "the field does not take an object of the kind [lindex $ref 0]"
    }
    return [lindex $ref 1]
}

# A value of a program for a transaction, in the form of a field.
proc ::bigip::model::_encode {name field value} {
    lassign $field id shape - kinds words closed
    if {[string match {@bigip/pending *} $value]} {return $value}
    switch -- $shape {
        integer - time {
            if {![string is entier -strict $value]} {::bigip::_invalid "-$name takes an integer, not $value"}
            return [::bigip::value number [expr {$value}]]
        }
        integer-or-word {
            if {[string is entier -strict $value]} {return [::bigip::value number [expr {$value}]]}
            if {$value ni $words} {::bigip::_invalid "-$name takes an integer or one of $words, not $value"}
        }
        flag - switch {
            if {![string is boolean -strict $value]} {::bigip::_invalid "-$name takes a Boolean, not $value"}
            if {$shape eq "flag"} {return [::bigip::value bool $value]}
            set value [lindex $words [expr {!$value}]]
        }
        words {
            if {$closed && $value ni $words} {::bigip::_invalid "-$name takes one of $words, not $value"}
        }
        address - endpoint - network {set value [_text $value]}
        monitors {
            if {[info object isa object $value]} {set value [_target $value $kinds]}
        }
        link - link-or-word {set value [_target $value $kinds]}
        links - texts - integers - addresses - networks {
            if {$closed && $shape eq "texts"} {
                foreach item $value {
                    if {$item ni $words} {::bigip::_invalid "-$name takes words of $words, not $item"}
                }
            }
            set items [lmap item $value {
                list 1 [expr {$shape eq "links" ? [_target $item $kinds] : [_text $item]}]
            }]
            return [list @bigip/value [list 5 $items]]
        }
    }
    return [::bigip::value text $value]
}

# The edit of an object, or of a part of it. A transaction gives it:
#
#   set edit [$tx edit $pool]
#   $edit configure -description checkout -min_active_members 2
#   $edit clear allow_nat
#   [$edit part members /Common/web1:80] configure -ratio 5
#
# An edit changes only the draft of its transaction, and the transaction owns it.
oo::class create ::bigip::model::Edit {
    superclass ::bigip::Owned
    variable tx ref path item class parts

    constructor {transaction key {itemPath {}} {itemRef {}}} {
        set tx $transaction
        set ref $key
        set path $itemPath
        set item [expr {$itemRef eq {} ? $key : $itemRef}]
        set class [::bigip::model::class [lindex $item 0]]
        if {[$class access] ne "manage"} {
            ::bigip::_invalid "the library cannot change [$class kind]"
        }
        set parts {}
    }

    # The ref of the object or the part.
    method ref {} {return $item}

    # The names of the fields that a program can change.
    method fields {} {
        return [lmap name [$class fields] {
            if {![lindex [::bigip::model::_field $class $name] 2]} continue
            set name
        }]
    }

    # Sets fields, or none of them if a value does not fit its field. A link takes an object or a full
    # path, and a field for a secret takes a ::bigip::SecretToken or the name of a secret.
    method configure {args} {
        dict for {id value} [my Encoded $args secrets] {$tx set $ref [list {*}$path $id] $value}
        dict for {id token} $secrets {$tx secret $ref [list {*}$path $id] $token}
        return
    }

    # Gives fields back their default.
    method clear {args} {
        foreach id [lmap name $args {lindex [my Field $name] 0}] {
            $tx clear $ref [list {*}$path $id]
        }
        return
    }

    # The edit of a part, such as a member of a pool.
    method part {field name} {
        lassign [my Field $field {parts attachments}] id - - kind
        if {![dict exists $parts $id $name] || ![info object isa object [dict get $parts $id $name]]} {
            dict set parts $id $name \
                [my own ::bigip::model::Edit $tx $ref [list {*}$path $id $name] [list $kind $name $item]]
        }
        return [dict get $parts $id $name]
    }

    # Adds a part with its fields, and returns its edit.
    method add {field name args} {
        set part [my part $field $name]
        set fields [$part Encoded $args secrets]
        $tx add [$part ref] $fields
        dict for {id token} $secrets {$tx secret [$part ref] [list $id] $token}
        return $part
    }

    # Deletes a part.
    method remove {field name} {
        lassign [my Field $field {parts attachments}] - - - kind
        $tx delete [list $kind $name $item]
        return
    }

    method Field {name {shapes {}}} {
        set field [::bigip::model::_field $class $name]
        if {![lindex $field 2]} {::bigip::_invalid "a program cannot change $name"}
        if {([lindex $field 1] in {parts attachments}) != [llength $shapes]>0} {
            ::bigip::_invalid [expr {[llength $shapes] ? "$name has no parts" : "$name has parts: use part, add and remove"}]
        }
        return $field
    }

    # The value of each field of `-name value` pairs, by the name of the field in the catalogue.
    method Encoded {arguments secretsVariable} {
        upvar 1 $secretsVariable secrets
        set secrets {}
        set fields {}
        if {[llength $arguments] % 2} {::bigip::_invalid "each field needs a value: $arguments"}
        foreach {option value} $arguments {
            if {[string index $option 0] ne "-"} {::bigip::_invalid "a field starts with a hyphen, not $option"}
            set name [string range $option 1 end]
            set field [my Field $name]
            if {[lindex $field 1] eq "secret"} {
                dict set secrets [lindex $field 0] $value
            } else {
                dict set fields [lindex $field 0] [::bigip::model::_encode $name $field $value]
            }
        }
        return $fields
    }
    export Encoded
}
