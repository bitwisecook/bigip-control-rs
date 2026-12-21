# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The drivers over a connection. Give one driver, or a list of them in order, for each authority
# to `::bigip::Adaptor open`. A driver keeps its own copy of each connection and driver that it
# gets, so you can destroy them after. The adaptor takes a copy of each driver.
#
#   set https [::bigip::Connection https bigip.example:443 admin]
#   set rest [::bigip::RestDriver new $https -tmui [::bigip::TmuiDriver new $https]]
#   set adaptor [::bigip::Adaptor open [dict create bigip.example $rest] \
#       -providers [dict create credentials password_of]]

# The handle of a driver of the native extension.
oo::class create ::bigip::adaptor::DriverHandle {
    superclass ::bigip::adaptor::Handle

    constructor {kind connection} {
        package require bigip::native 1.0
        next [::bigip::_adaptor driver $kind [::bigip::_handle_of $connection ::bigip::Connection connection]]
    }
    # Gives the driver the tmui driver of the same device, for the items that only the
    # Configuration utility writes.
    method Tmui {tmui} {
        my Native driver_tmui [::bigip::_handle_of $tmui ::bigip::TmuiDriver "tmui driver"]
    }
}

# The iControl REST driver, for reads and writes. -tmui is a ::bigip::TmuiDriver.
oo::class create ::bigip::RestDriver {
    superclass ::bigip::adaptor::DriverHandle

    constructor {connection args} {
        set options [::bigip::_options $args {-tmui {}}]
        next rest $connection
        if {[dict get $options -tmui] ne {}} {my Tmui [dict get $options -tmui]}
    }
}

# The tmsh driver, for reads and writes. -tmui is a ::bigip::TmuiDriver. -asm is a connection that
# carries the `/mgmt/tm/asm` routes, such as `::bigip::Connection asm_shell`. -shell is a shell
# connection of the same device, for ZoneRunner.
oo::class create ::bigip::TmshDriver {
    superclass ::bigip::adaptor::DriverHandle

    constructor {connection args} {
        set options [::bigip::_options $args {-tmui {} -asm {} -shell {}}]
        next tmsh $connection
        if {[dict get $options -tmui] ne {}} {my Tmui [dict get $options -tmui]}
        foreach option {asm shell} {
            set carrier [dict get $options -$option]
            if {$carrier ne {}} {
                my Native driver_$option [::bigip::_handle_of $carrier ::bigip::Connection connection]
            }
        }
    }
}

# The tmctl statistics driver over a shell connection. Use with a REST or tmsh configuration driver.
oo::class create ::bigip::TmctlDriver {
    superclass ::bigip::adaptor::DriverHandle

    constructor {connection} {
        next tmctl $connection
    }
}

# The archive driver (UCS, SCF or QKView) over a file or bytes: read-only.
oo::class create ::bigip::ArchiveDriver {
    superclass ::bigip::adaptor::DriverHandle

    constructor {connection} {
        next archive $connection
    }
}

# The tmui driver over an HTTPS connection. It is only the -tmui option of a REST or tmsh driver.
oo::class create ::bigip::TmuiDriver {
    superclass ::bigip::adaptor::DriverHandle

    constructor {connection} {
        next tmui $connection
    }
}
