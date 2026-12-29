# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The transport to one authority. It holds no password: at each login the driver asks the
# `credentials` command of the providers of the adaptor. Make a connection with a class method,
# and give it to a driver. The driver keeps its own copy, so you can destroy the connection after.
#
#   set https [::bigip::Connection https bigip.example:443 admin]
#   set driver [::bigip::RestDriver new $https]
oo::class create ::bigip::Connection {
    superclass ::bigip::adaptor::Handle

    # HTTPS to a management authority, such as `bigip.example:443`, for one account. The
    # certificate of the device must come from a public certificate authority. `-ca_file` or
    # `-ca_pem` gives your own authorities, as a PEM file or PEM text, in place of the public ones.
    self method https {authority account args} {
        set options [::bigip::_options $args {-verify_tls 1 -ca_file {} -ca_pem {}}]
        set verify [dict get $options -verify_tls]
        if {![string is boolean -strict $verify]} {::bigip::_invalid "-verify_tls takes a Boolean"}
        # An empty value that the caller gives is an error of the library, and not the default.
        set ca {}
        foreach option {-ca_file -ca_pem} {
            if {[dict exists $args $option]} {lappend ca $option [dict get $options $option]}
        }
        return [my Make connection_https $authority $account [expr {$verify ? 1 : 0}] $ca]
    }
    # SSH to an authority, such as `bigip.example` or `bigip.example:2222`, for one account, with
    # an OpenSSH known-hosts file. The first connection to a new host records its key; a changed
    # key fails.
    self method ssh {authority account knownHosts} {
        return [my Make connection_ssh $authority $account $knownHosts]
    }
    # Tmsh through the authenticated Bash login of a native SSH connection.
    self method tmsh_over_bash {ssh} {
        return [my Make connection_tmsh_over_bash [::bigip::_handle_of $ssh ::bigip::Connection "SSH connection"]]
    }
    # The device shell and tmsh through the iControl REST driver of an HTTPS connection.
    self method shell_over_rest {https} {
        return [my Make connection_shell_over_rest [::bigip::_handle_of $https ::bigip::Connection connection]]
    }
    # The `/mgmt/tm/asm` routes through the device shell of a connection, for `-asm` of a tmsh
    # driver.
    self method asm_shell {shell} {
        return [my Make connection_asm_shell [::bigip::_handle_of $shell ::bigip::Connection connection]]
    }
    # A local file, such as a UCS or an SCF. It is read when a driver asks.
    self method file {path} {
        return [my Make connection_file $path]
    }
    # Bytes in memory, such as an archive, with a name for provenance. The connection keeps a copy.
    self method bytes {name content} {
        return [my Make connection_bytes $name $content]
    }
    # The fixture device, for tests: iControl REST and tmsh.
    self method fixture {device} {
        return [my Make connection_fixture [::bigip::_handle_of $device ::bigip::FixtureDevice "fixture device"]]
    }
    # iControl REST through an ::bigip::Exchange that you write, which adds the credentials
    # itself. Its command runs on the thread of this interpreter.
    self method exchange {exchange} {
        if {![info object isa typeof $exchange ::bigip::Exchange]} {
            ::bigip::_invalid "an exchange is a ::bigip::Exchange"
        }
        return [my Make connection_exchange [list [info object namespace $exchange]::my Reply] \
            [$exchange verify_tls]]
    }
    self method Make {operation args} {
        package require bigip::native 1.0
        return [my new [::bigip::_adaptor $operation {*}$args]]
    }

    # A new connection for another account. A driver reads the roles of the account at the first
    # qualify, and refuses what they do not permit. HTTPS and SSH log in as it.
    method with_account {account} {
        return [[info object namespace ::bigip::Connection]::my new [my Native connection_with_account $account]]
    }
}
# Only the class methods make a connection.
oo::objdefine ::bigip::Connection unexport new create

# The handle of the native extension in an object of a class, or an error that names `what`.
proc ::bigip::_handle_of {value class what} {
    if {![info object isa typeof $value $class]} {
        ::bigip::_invalid "expected a $what, not $value"
    }
    return [[info object namespace $value]::my Handle]
}
