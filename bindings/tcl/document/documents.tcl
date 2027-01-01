# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The documents of the engines that extend BIG-IP. Each engine has a namespace, such as
# ::bigip::document::as3, with a class for each block:
#
#   set declaration [::bigip::document::parse as3 $json]
#   foreach finding [$declaration findings] {puts [dict get $finding text]}
#   foreach service [$declaration all as3::ServiceHttps] {
#       puts [[$service pool] load_balancing_mode]      ;# least-connections-member
#       set entry [lindex [[$service server_tls] certificates] 0]
#       puts [[[$entry certificate] node] path]         ;# /web/app/certificate
#   }
#   $declaration destroy
#
# The engines are as3, onboarding, fast, declarative_api, iapps and iapps_lx. `bigip-control-generate
# tcl-documents` writes catalogue-<engine>.tcl, and the first use of an engine builds its classes.
#
# A block has a method for each property. A property that is not there gives its default, or an empty
# string. A link gives its object: a block, or a ::bigip::document::DeviceLink. An address is a
# ::bigip::IPNetwork, a flag is 1 or 0, and a time is in milliseconds since 1970. A list is a list, a map
# is a dictionary, and a value for which the engine publishes no type is its JSON text. A read is an
# error for a value of a wrong type, and for a link that leads to nothing.
#
# No call here does I/O or changes a document. The document owns its objects: destroy it to free them.

namespace eval ::bigip::document {
    variable folder [file dirname [file normalize [info script]]]
    # The name of each engine in the library.
    variable engines {
        as3 as3 declarative_api declarative-api onboarding do fast fast iapps iapps iapps_lx iapps-lx
    }
    # For each loaded engine, the class of each ID. For each class, its ID and its properties.
    variable classes {}
    variable ids {}
    variable specs {}
}

# Reads a document from its JSON text, and checks it. What does not follow the types is in findings,
# and is no error here. With a class, such as as3::Pool, it reads one block that is not in a whole
# document, such as a reply of the engine.
proc ::bigip::document::parse {engine json {class {}}} {
    variable engines
    variable ids
    package require bigip::native 1.0
    _load $engine
    set id {}
    if {$class ne {}} {
        set class [class $class]
        if {[namespace tail [namespace qualifiers $class]] ne $engine} {
            ::bigip::_invalid "$class is not a class of the documents of $engine"
        }
        # The library selects the variant from the words of the block.
        set id [lindex [split [dict get $ids $class] :] 0]
    }
    set handle [::bigip::_adaptor document_parse [dict get $engines $engine] $id $json]
    set document [Document new $handle $engine]
    if {$class ne {}} {
        set root [$document root]
        if {![info object isa object $root] || ![info object isa typeof $root $class]} {
            $document destroy
            ::bigip::_invalid "the document is not a $class" bigip.document.type
        }
    }
    return $document
}

# The class of a name such as as3::Pool.
proc ::bigip::document::class {name} {
    variable ids
    set command ::bigip::document::[regsub {^(::)?(bigip::document::)?} $name {}]
    set engine [namespace tail [namespace qualifiers $command]]
    if {$engine ne "document"} {_load $engine}
    if {![dict exists $ids $command] && $command ni {::bigip::document::Block ::bigip::document::UnknownBlock}} {
        ::bigip::_invalid "no class of a document has the name $name"
    }
    return $command
}

# The full name of each class of an engine.
proc ::bigip::document::classes {engine} {
    variable classes
    _load $engine
    return [dict values [dict get $classes $engine]]
}

proc ::bigip::document::_load {engine} {
    variable engines
    variable classes
    variable folder
    if {![dict exists $engines $engine]} {
        ::bigip::_invalid "no types for the documents of $engine: use [join [dict keys $engines] {, }]"
    }
    if {![dict exists $classes $engine]} {
        source [file join $folder catalogue-$engine.tcl]
    }
}

# Builds the classes of an engine. catalogue-<engine>.tcl calls it.
proc ::bigip::document::_engine {engine members} {
    variable classes
    variable ids
    variable specs
    namespace eval $engine {}
    set built {}
    dict for {name spec} $members {
        lassign $spec id above others native properties
        set command ::bigip::document::${engine}::$name
        set base [expr {$above eq {} ? "::bigip::document::Block" : [dict get $built $above]}]
        oo::class create $command [list superclass $base]
        dict for {property facts} $properties {
            oo::define $command forward $property my Read $property [lindex $facts 0]
        }
        if {$others ne {}} {oo::define $command forward $others my Others}
        foreach method $native {
            oo::define $command forward $method my [dict get {
                object NativeObject native_objects NativeObjects view NativeView
            } $method]
        }
        set known [expr {$above eq {} ? {} : [dict get $specs $base]}]
        dict set specs $command [dict merge $known $properties]
        oo::objdefine $command forward properties ::bigip::document::_properties $command
        oo::objdefine $command forward words ::bigip::document::_words $command
        dict set ids $command $id
        dict set built $id $command
    }
    dict set classes $engine $built
}

proc ::bigip::document::_properties {command} {
    variable specs
    return [dict keys [dict get $specs $command]]
}

# The words that this version knows for a property. A document can have more.
proc ::bigip::document::_words {command property} {
    variable specs
    if {![dict exists $specs $command $property]} {
        return -code error -errorcode [list TCL LOOKUP FIELD $property] "$command has no property $property"
    }
    return [lindex [dict get $specs $command $property] 1]
}

proc ::bigip::document::_is {class base} {
    while {$class ne $base} {
        set class [lindex [info class superclasses $class] 0]
        if {$class in {{} ::oo::object}} {return 0}
    }
    return 1
}

# A document, with its objects, its links and its check.
oo::class create ::bigip::document::Document {
    superclass ::bigip::adaptor::Handle
    variable engine version findings blocks objects

    constructor {name module} {
        next $name
        set engine $module
        lassign [my Native document_facts] version findings blocks
        set objects {}
    }

    # The module of the engine, such as as3.
    method engine {} {return $engine}
    # The version of the engine that the types are from.
    method version {} {return $version}

    # What does not follow the types: a list of dictionaries with the level, the path, the rule, the
    # text, the property and the expected types. The level error is a wrong type. A warning can be correct
    # for another version of the engine. A finding never has a value of the document.
    method findings {} {return $findings}

    # The block of the whole document, or a list of them.
    method root {} {return [my value {*}[my Native document_root]]}

    # Each block of a class, at any depth.
    method all {class} {
        set class [::bigip::document::class $class]
        set found {}
        dict for {path id} $blocks {
            if {[::bigip::document::_is [my ClassOf $id] $class]} {lappend found [my at $path]}
        }
        return $found
    }

    # The block at a JSON pointer, such as /web/app/pool, or an empty string.
    method at {path} {
        if {$path ne {} && [string index $path 0] ne "/"} {::bigip::_invalid "a JSON pointer starts with /"}
        if {![dict exists $blocks $path]} {return {}}
        set id [dict get $blocks $path]
        return [my Shared [list block $path] [my ClassOf $id] [self] $path $id]
    }

    # The JSON of the document, with its secrets.
    method json {} {return [my Native document_json {}]}

    # The native objects that a document of DO or of the Declarative API sets.
    method view {} {return [my Shared view ::bigip::adaptor::View [my Native document_view]]}

    method native {path index} {
        set view [my view]
        set path [dict get [my Native document_block $path] native]
        set ref [::bigip::_adaptor view_document_object [$view handle] $path $index]
        return [expr {$ref eq {} ? {} : [$view object $ref]}]
    }

    method read {operation path args} {
        return [my Native document_$operation $path {*}$args]
    }

    # A value of the library, which is the list {form data}, in its Tcl form.
    method value {{form {}} {data {}}} {
        switch -- $form {
            block {return [my at $data]}
            device {return [my Shared [list device $data] ::bigip::document::DeviceLink {*}$data]}
            network {return [my Shared [list network $data] ::bigip::IPNetwork $data]}
            list {return [lmap item $data {my value {*}$item}]}
            map {return [dict map {name item} $data {my value {*}$item}]}
            default {return $data}
        }
    }
    unexport native read value

    method ClassOf {id} {
        upvar #0 ::bigip::document::classes classes
        if {[dict exists $classes $engine $id]} {return [dict get $classes $engine $id]}
        return ::bigip::document::UnknownBlock
    }

    # One object for each key, which the document owns.
    method Shared {key class args} {
        if {![dict exists $objects $key] || ![info object isa object [dict get $objects $key]]} {
            dict set objects $key [my own $class {*}$args]
        }
        return [dict get $objects $key]
    }
}

# A block of a document. Its class has a method for each property.
oo::class create ::bigip::document::Block {
    superclass ::bigip::Owned
    variable document path type node

    constructor {owner place id} {
        set document [info object namespace $owner]
        set path $place
        set type $id
    }

    # The Node: the path, the JSON and the users of the block.
    method node {} {
        if {![info exists node] || ![info object isa object $node]} {
            set node [my own ::bigip::document::Node $document $path $type]
        }
        return $node
    }

    method Read {property id args} {
        if {[llength $args]} {
            return -code error -errorcode {TCL WRONGARGS} "wrong # args: should be \"[self] $property\""
        }
        return [${document}::my value {*}[${document}::my read value $path $id]]
    }

    # A dictionary from each name that the document gives to its object or its value.
    method Others {} {
        return [${document}::my value {*}[${document}::my read others $path]]
    }

    method NativeObject {} {return [${document}::my native $path 0]}
    method NativeObjects {} {
        set found {}
        while {[set object [${document}::my native $path [llength $found]]] ne {}} {
            lappend found $object
        }
        return $found
    }
    method NativeView {} {return [${document}::my view]}
}

# A block whose class the types do not have. Its node has the JSON.
oo::class create ::bigip::document::UnknownBlock {
    superclass ::bigip::document::Block
}

# The place of a block in its document. It is beside the block, which can have a property of any name.
oo::class create ::bigip::document::Node {
    variable document path type facts

    constructor {owner place id} {
        set document $owner
        set path $place
        set type $id
        set facts [${document}::my read block $path]
    }

    # The JSON pointer of the block, such as /web/app/pool.
    method path {} {return $path}
    # The path for a person. It has * in the place of a name that is a secret.
    method text {} {
        set shown [dict get $facts shown]
        return [expr {$shown eq {} ? "the document" : $shown}]
    }
    # The name that the document gives to the block, such as pool.
    method name {} {return [dict get $facts name]}
    # The class of the engine, such as Monitor:http. It is empty if the types do not have it.
    method type {} {return $type}
    # The block that has this one, or an empty string for the whole document.
    method parent {} {
        foreach parent [dict get $facts parent] {return [${document}::my at $parent]}
        return {}
    }
    # Each link that leads to the block: a list of dictionaries with the object that has the link, and
    # the JSON pointer of the link.
    method used_by {} {
        return [lmap user [dict get $facts users] {
            lassign $user block link
            dict create object [${document}::my at $block] path $link
        }]
    }
    # Whether the document gives a property, by its name in the document. If not, a read gives the default.
    method given {property} {return [expr {$property in [dict get $facts given]}]}
    # The names in the document that the class does not have.
    method unknown_properties {} {return [dict get $facts unknown]}
    # The JSON of the block, with its secrets.
    method json {} {return [${document}::my read json $path]}
}

# An object of a device that a document names with its path.
oo::class create ::bigip::document::DeviceLink {
    variable path kinds address

    constructor {text {types {}} {place {}}} {
        set path $text
        set kinds $types
        set address $place
    }

    # The full path, such as /Common/http, or the ID of an object that has no path.
    method path {} {return $path}
    # The kinds that the object can have. ltm/monitor/* is each monitor. Empty if the types do not say.
    method kinds {} {return $kinds}
    # The address in the REST service, if the document names the object with one.
    method address {} {return $address}

    # The object in a view of the device. It is an error if the load did not read a kind that the object
    # can have, and if the device does not have the object.
    method find {view} {
        return [$view object [::bigip::_adaptor view_named [$view handle] $kinds $path]]
    }
}
