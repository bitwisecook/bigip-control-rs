# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The fixture device, for tests.

# A device in memory with one pool, for tests. `members` is a dictionary from the full name of
# each member to its ratio.
oo::class create ::bigip::FixtureDevice {
    superclass ::bigip::adaptor::Handle

    constructor {pool args} {
        package require bigip::native 1.0
        if {$pool eq "-handle"} {
            next [lindex $args 0]
        } else {
            if {[llength $args] != 1} {::bigip::_invalid "usage: FixtureDevice new pool members"}
            next [::bigip::_adaptor fixture $pool [lindex $args 0]]
        }
    }

    # A copy that verifies its transport, so it carries secrets. It shares the state of the device.
    method verified {} {
        return [my own ::bigip::FixtureDevice -handle [my Native fixture_verified]]
    }
    method add_monitor {name interval} {my Native fixture_monitor $name $interval}
    # Adds an access profile, applied, with a policy of two items: <profile>_ent with the caption
    # Start, and <profile>_end with Allow. A change of an item is an apply cycle, so with another
    # change it makes a switch.
    method add_portal {profile} {my Native fixture_portal $profile}
    # Adds a virtual server that uses the profile, so traffic uses it.
    method serve {virtual profile} {my Native fixture_serve $virtual $profile}
    # The number of profiles of a virtual server.
    method virtual_profiles {virtual} {return [my Native fixture_virtual_profiles $virtual]}
    method ratio {pool member} {return [my Native fixture_ratio $pool $member]}
    # True once a monitor has a password. The fixture never gives it back.
    method has_password {monitor} {return [my Native fixture_password $monitor]}
    method commits {} {return [dict get [my Native fixture_counts] commits]}
    # The number of requests that were not a GET.
    method writes {} {return [dict get [my Native fixture_counts] writes]}
    # The number of lock and token data groups on the device.
    method locks {} {return [dict get [my Native fixture_counts] locks]}

    # Answers one request in the command of a driver, so a driver in Tcl can give each request to
    # the fixture. The fixture writes the answer for the library, and the command result is then
    # not used.
    method answer {request} {my Native fixture_answer $request}
}
