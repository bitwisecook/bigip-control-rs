# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The classes of the kinds of the catalogue. `bigip-control-generate tcl` writes catalogue.tcl, which
# lists each module and its classes, and catalogue-<module>.tcl with the fields of each module. The
# library builds a class on its first use.
#
# Each kind, such as ltm/pool, has a TclOO class, such as ::bigip::model::ltm::Pool. A view gives its
# objects, and an object has a method for each field:
#
#   set pool [$view get ltm::Pool /Common/web]
#   $pool load_balancing_mode                   ;# round-robin
#   $pool description                           ;# an empty string: not set
#   $pool allow_nat                             ;# 1 or 0
#   dict for {name member} [$pool members] {}   ;# each part, by name
#   [$server default_pool] name                 ;# a link gives the other object
#   $server profiles ltm::ProfileClientSsl      ;# the targets of one class
#
# A field that the load did not read is an error, and never an empty string. The class methods kind,
# access, fields and words tell what the catalogue knows of a class.
#
# A name of a class can be short, such as ltm::Pool, or full, and the kind ltm/pool also works.

namespace eval ::bigip::model {
    variable folder [file dirname [file normalize [info script]]]
    variable loaded {}
    # The class of each kind, and the kind of each class.
    variable classes {}
    variable kinds {}
    # The access and the fields of each class of the loaded modules.
    variable specs {}
}

source [file join $::bigip::model::folder catalogue.tcl]

apply {{} {
    variable modules
    variable classes
    variable kinds
    dict for {module members} $modules {
        namespace eval $module {}
        dict for {class kind} $members {
            set command ::bigip::model::${module}::$class
            dict set classes $kind $command
            dict set kinds $command $kind
            # The first use of a class builds it.
            set ::auto_index($command) [list ::bigip::model::_define $command]
        }
    }
} ::bigip::model}

# The digest of the catalogue of the classes.
proc ::bigip::model::catalogue {} {
    variable catalogue
    return $catalogue
}

# The name of each module, such as ltm.
proc ::bigip::model::modules {} {
    variable modules
    return [dict keys $modules]
}

# The full name of each class of a module.
proc ::bigip::model::classes {module} {
    variable modules
    if {![dict exists $modules $module]} {
        ::bigip::_invalid "the catalogue has no module $module"
    }
    return [lmap class [dict keys [dict get $modules $module]] {string cat ::bigip::model::${module}:: $class}]
}

# The class of a name such as ltm::Pool, or of a kind such as ltm/pool.
proc ::bigip::model::class {name} {
    variable classes
    variable kinds
    if {[dict exists $classes $name]} {
        set command [dict get $classes $name]
    } else {
        set command ::bigip::model::[regsub {^(::)?(bigip::model::)?} $name {}]
        if {![dict exists $kinds $command]} {
            ::bigip::_invalid "the catalogue has no class $name"
        }
    }
    _define $command
    return $command
}

# The kind of a class. A kind that has no class stays as it is, and the device tells if it has it.
proc ::bigip::model::kind {name} {
    variable kinds
    if {[string match */* $name]} {return $name}
    tailcall dict get $kinds [class $name]
}

# The ref of an object, or the ref itself.
proc ::bigip::model::_ref {object} {
    if {[info object isa object $object] && [info object isa typeof $object ::bigip::model::Object]} {
        return [$object ref]
    }
    return $object
}

# The text of a value of an address, a network or a monitor rule, or the text itself.
proc ::bigip::model::_text {value} {
    if {[info object isa object $value] && "text" in [info object methods $value -all]} {
        return [$value text]
    }
    return $value
}

# Keeps the data of one module. catalogue-<module>.tcl calls it.
proc ::bigip::model::_module {module members} {
    variable specs
    dict for {class spec} $members {
        dict set specs ::bigip::model::${module}::$class $spec
    }
}

proc ::bigip::model::_define {command} {
    variable folder
    variable loaded
    variable kinds
    variable specs
    if {[info object isa object $command]} return
    set module [namespace tail [namespace qualifiers $command]]
    if {$module ni $loaded} {
        source [file join $folder catalogue-$module.tcl]
        lappend loaded $module
    }
    lassign [dict get $specs $command] access fields
    set kind [dict get $kinds $command]
    oo::class create $command {superclass ::bigip::model::Object}
    dict for {name field} $fields {
        oo::define $command forward $name my Read $name
        if {[lindex $field 1] eq "attachments"} {
            oo::define $command forward ${name}_entries my Parts $name
        }
    }
    foreach {name value} [list kind $kind access $access fields [dict keys $fields]] {
        oo::objdefine $command forward $name ::return -level 0 $value
    }
    # The words that the catalogue knows for a field. A later version can have more.
    oo::objdefine $command forward words ::bigip::model::_words $command
    switch -- $kind {
        ltm/pool/members {oo::define $command forward endpoint my Endpoint}
        sys/file/ssl-cert {oo::define $command forward matches my Matches}
        sys/db {
            oo::define $command forward typed_value my TypedVariable value
            oo::define $command forward typed_default my TypedVariable default
            oo::define $command forward is_outside_range my IsOutside value
            oo::define $command forward is_default_outside_range my IsOutside default
            oo::define $command forward permits my VariableRange
        }
    }
}

proc ::bigip::model::_field {command name} {
    variable specs
    set fields [lindex [dict get $specs $command] 1]
    if {![dict exists $fields $name]} {
        return -level 2 -code error -errorcode [list TCL LOOKUP FIELD $name] \
            "[string range $command 16 end] has no field $name"
    }
    return [dict get $fields $name]
}

proc ::bigip::model::_words {command name} {
    return [lindex [_field $command $name] 4]
}

# An object of a view. The view owns it, and gives the same object each time.
oo::class create ::bigip::model::Object {
    superclass ::bigip::Owned
    variable view handle ref values

    constructor {owner name key} {
        set view $owner
        set handle $name
        set ref $key
        set values {}
    }

    # The list {kind name}, and for a part {kind name ref-of-its-object}. It names the object in a
    # load and in a transaction.
    method ref {} {return $ref}
    method kind {} {return [lindex $ref 0]}
    # The full path. The only object of its kind has an empty name.
    method name {} {return [lindex $ref 1]}
    method view {} {return $view}
    # The object that has this part, or an empty string.
    method parent {} {
        if {[llength $ref] < 3} {return {}}
        return [$view object [lindex $ref 2]]
    }

    # The state of a field: known, null, unset, unread or opaque.
    method field_state {name} {
        set id [lindex [::bigip::model::_field [info object class [self]] $name] 0]
        set fields [dict get [my to_dict] fields]
        return [expr {[dict exists $fields $id state] ? [dict get $fields $id state] : "unread"}]
    }

    # The full path of the target of a link, or the list of them for a field with more links. It works
    # without the target.
    method names {name} {
        lassign [::bigip::model::_field [info object class [self]] $name] id shape
        set names [lmap link [my Links $name] {dict get $link name}]
        return [expr {$shape in {link link-or-word} ? [lindex $names 0] : $names}]
    }

    # Each link of a field as a dictionary: its name, and the object, or the errorcode and the message
    # that tell why the view does not have it.
    method links {name {class {}}} {
        return [lmap link [my Links $name $class] {
            if {[dict exists $link ref]} {
                set link [dict create name [dict get $link name] object [$view object [dict get $link ref]]]
            }
            set link
        }]
    }

    # The objects with a link to this one. A certificate gives the entries of the client SSL profiles.
    method used_by {{class {}}} {
        set kind [expr {$class eq {} ? {} : [::bigip::model::kind $class]}]
        set users {}
        foreach link [::bigip::_adaptor object_users $handle $ref] {
            if {$kind eq {} || ![dict exists $link ref] || [lindex [dict get $link ref] 0] eq $kind} {
                lappend users [my Target $link]
            }
        }
        return $users
    }

    # The object as a dictionary: the key, the source, the presence, the revision if there is one, the
    # fields with their states, the sources, the differences and the parts.
    method to_dict {} {return [::bigip::_adaptor object_dict $handle $ref]}

    method Links {name {class {}}} {
        lassign [::bigip::model::_field [info object class [self]] $name] id shape - - - - through filter
        if {$shape ni {link link-or-word links attachments monitors}} {
            ::bigip::_invalid "$name is not a field with links"
        }
        set kind [expr {$class eq {} ? {} : [::bigip::model::kind $class]}]
        if {$filter ne {}} {
            if {$kind ne {} && $kind ne $filter} {return {}}
            set kind $filter
        }
        return [::bigip::_adaptor object_links $handle $ref $id $through $kind]
    }

    # The object at the end of a link.
    method Target {link} {
        if {![dict exists $link ref]} {
            return -code error -errorcode [dict get $link errorcode] [dict get $link message]
        }
        return [$view object [dict get $link ref]]
    }

    method Parts {name} {
        lassign [::bigip::model::_field [info object class [self]] $name] id - - kind
        return [dict map {part key} [::bigip::_adaptor object_parts $handle $ref $id $kind] {$view object $key}]
    }

    # The value of a field, in the form of its shape. An empty string is a field that is not set.
    method Read {name args} {
        lassign [::bigip::model::_field [info object class [self]] $name] id shape - - words
        if {[llength $args] > ($shape in {links attachments})} {
            set more [expr {$shape in {links attachments} ? " ?class?" : {}}]
            return -code error -errorcode {TCL WRONGARGS} "wrong # args: should be \"[self] $name$more\""
        }
        switch -- $shape {
            parts - block-map {return [my Parts $name]}
            block-list {return [dict values [my Parts $name]]}
            block {return [lindex [dict values [my Parts $name]] 0]}
            links - attachments {return [lmap link [my Links $name {*}$args] {my Target $link}]}
            link - link-or-word {
                foreach link [my Links $name] {return [my Target $link]}
                if {$shape eq "link"} {return {}}
            }
        }
        lassign [::bigip::_adaptor object_value $handle $ref $id] type value
        if {$type eq {}} {return {}}
        switch -- $shape {
            integer - time {
                if {$type eq "flag"} {return [expr {$value ? 1 : 0}]}
                if {![string is entier -strict $value]} {my Misfit $id $value}
                return $value
            }
            flag - switch {
                if {$type eq "flag"} {return [expr {$value ? 1 : 0}]}
                if {$shape eq "switch" && $value in $words} {return [expr {$value eq [lindex $words 0]}]}
                return [expr {[string tolower $value] in {true yes enabled enable 1}}]
            }
            address {return [my Value $id ::bigip::IPAddress $value]}
            endpoint {return [my Value $id ::bigip::Endpoint $value]}
            network {return [my Value $id ::bigip::IPNetwork $value]}
            target {return [my Value $id ::bigip::ProbeTarget $value]}
            monitors {
                if {![dict exists $values $id] || ![info object isa object [dict get $values $id]]} {
                    if {[catch {::bigip::_offline {} monitor_policy $value} policy]} {my Misfit $id $value}
                    dict set values $id [my own ::bigip::MonitorPolicy $policy]
                }
                return [dict get $values $id]
            }
            texts - integers - addresses - networks {
                if {$type eq "list"} {return $value}
                return [expr {$value in {{} none} ? {} : [list $value]}]
            }
            link-or-word {return [expr {$value eq "none" ? {} : $value}]}
            default {return $value}
        }
    }

    # An object of a value class, which this object owns.
    method Value {id class text} {
        if {![dict exists $values $id] || ![info object isa object [dict get $values $id]]} {
            if {[catch {my own $class $text} value]} {my Misfit $id $text}
            dict set values $id $value
        }
        return [dict get $values $id]
    }

    method Misfit {id text} {
        tailcall ::bigip::_adaptor object_misfit $ref $id $text
    }

    # The address and the port of a pool member, from its address or its name. It is empty if neither
    # has an address.
    method Endpoint {} {
        if {![dict exists $values {}] || ![info object isa object [dict get $values {}]]} {
            set found [::bigip::Endpoint of_member [my to_dict]]
            if {$found eq {}} {return {}}
            dict set values {} [my own ::bigip::Endpoint [$found text]]
            $found destroy
        }
        return [dict get $values {}]
    }

    # The value or the default of a database variable in the type that the range of the device gives. A
    # switch is 1 or 0, and an address is an object. A value outside the range is the text of the device.
    method TypedVariable {part} {
        lassign [::bigip::_adaptor object_variable $handle $ref $part] type value
        if {$type eq "address"} {return [my Value "typed $part" ::bigip::IPAddress $value]}
        return $value
    }

    method IsOutside {part} {
        return [expr {[lindex [::bigip::_adaptor object_variable $handle $ref $part] 0] eq "outside"}]
    }

    # The values that the device permits, also for a secret: type, words, min, max and text. An empty
    # min or max is no limit.
    method VariableRange {} {return [::bigip::_adaptor object_variable $handle $ref range]}

    # True if a certificate and a key have the same public key. It is an error if the view cannot tell,
    # for example because the key has a passphrase.
    method Matches {key} {
        if {![info object isa object $key] || ![info object isa typeof $key ::bigip::model::Object]} {
            ::bigip::_invalid "matches takes the object of a key"
        }
        return [::bigip::_adaptor object_pair $handle $ref [[$key view] handle] [$key ref]]
    }
}
