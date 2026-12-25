# SPDX-License-Identifier: MIT

# Find the secrets of a manifest with a secret agent.
#
# The agent runs beside the program and has a map in TOML. The map tells where each secret is. The
# program shows only the length of a secret, and never the secret. It does not connect to a device.
#
#   tclsh secrets.tcl agent.toml manifest.json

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
# Load the map, and give the agent one resolver for each type of store in the map.
set map [::bigip::SecretMap new [contents $mapPath]]
set agent [::bigip::SecretAgent new $map {file mounted_file}]

# Ask the library for the secrets that the manifest names. A manifest has tokens, and never a
# secret.
set manifest [contents $manifestPath]
set estate [::bigip::Estate new]

set application [dict get [::json::json2dict $manifest] application]
dict for {authority tokens} [$estate secrets [::bigip::Value json $manifest]] {
    foreach token $tokens {
        try {
            # The agent gives the secret to this script only. It destroys the secret after
            # the script.
            $agent with $application $token value {
                puts "$authority [$token text] [$value length] bytes"
            }
        } trap {BIGIP SECRET} {- options} {
            # The code of the error tells the reason, for example that the store does not have the
            # secret.
            puts "$authority [$token text] [lindex [dict get $options -errorcode] 2]"
        }
    }
}
