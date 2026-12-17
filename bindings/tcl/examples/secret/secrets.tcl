# SPDX-License-Identifier: MIT

# Checks that an agent can supply the secrets of a plan.

package require bigip::binding 2.0
package require json
if {$argc != 2} {error "usage: secrets.tcl agent.toml manifest.json"}

proc contents {path} {
    set file [open $path r]
    try {
        fconfigure $file -encoding utf-8
        return [read $file]
    } finally {
        close $file
    }
}

# Reads a secret that another program, such as Vault Agent, writes to a file.
proc mounted_file {lookup} {
    set path [file join [dict get $lookup settings directory] [dict get $lookup location]]
    if {![file isfile $path]} {throw {BIGIP SECRET not_found} "there is no such file"}
    return [regsub {\n$} [contents $path] {}]
}

lassign $argv mapPath manifestPath
set map [::bigip::SecretMap new [contents $mapPath]]
set agent [::bigip::SecretAgent new $map {file mounted_file}]

set manifest [contents $manifestPath]
set estate [::bigip::Estate new]

set application [dict get [::json::json2dict $manifest] application]
dict for {authority tokens} [$estate secrets [::bigip::Value json $manifest]] {
    foreach token $tokens {
        try {
            $agent with $application $token value {
                puts "$authority [$token text] [$value length] bytes"
            }
        } trap {BIGIP SECRET} {- options} {
            puts "$authority [$token text] [lindex [dict get $options -errorcode] 2]"
        }
    }
}
