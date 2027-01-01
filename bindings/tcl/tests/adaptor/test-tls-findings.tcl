# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)]} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0
set ::env(PATH) {}

proc same {actual expected message} {
    if {$actual ne $expected} {error "$message: expected $expected, found $actual"}
}

proc project {path} {
    set connection [::bigip::Connection file $path]
    set driver [::bigip::ArchiveDriver new $connection]
    set adaptor [::bigip::Adaptor open [dict create archive $driver]]
    try {
        set view [[$adaptor device archive] load -kinds {
            sys/file/ssl-cert ltm/profile/client-ssl ltm/profile/server-ssl ltm/cipher/group ltm/cipher/rule
        }]
        try {
            return [list [$view certificate_findings] [$view ssl_profile_findings]]
        } finally {
            $view destroy
        }
    } finally {
        $adaptor destroy
        $driver destroy
        $connection destroy
    }
}

lassign $argv archive scf
lassign [project $archive] report
same [dict get $report unread] {} "no unread files"
same [llength [dict get $report certificates]] 4 "certificate count"
lassign [lrange [dict get $report certificates] 1 2] leaf issuer
same [dict get $leaf path] /Common/www.crt "leaf path"
same [dict get $leaf position] 1 "leaf position"
same [dict get $leaf expires] {seconds 1804895999 nanoseconds 0} "leaf expiry"
same [dict get $leaf subject] CN=www.example.test,O=Example,C=AU "leaf subject"
same [string match {*Example Issuing CA*} [dict get $leaf issuer]] 1 "leaf issuer"
same [dict get $leaf key] {algorithm ec bits 256 curve prime256v1} "leaf key"
same [dict get $issuer path] [dict get $leaf path] "issuer bundle path"
same [dict get $issuer position] 2 "issuer bundle position"
same [dict get $issuer key] {algorithm rsa bits 3072} "issuer key without a curve"

lassign [project $scf] files profiles
same [dict get $files certificates] {} "SCF has no certificate bodies"
same [llength [dict get $files unread]] 3 "SCF unread count"
set unread [lindex [dict get $files unread] 1]
same [dict get $unread path] /Common/www.crt "unread file path"
same [expr {[dict get $unread reason] ne {}}] 1 "unread reason"

same [lmap row $profiles {dict get $row path}] \
    {/Shop/legacy /Shop/pqc /Shop/pqc-without-tls13 /Shop/unknown /Shop/to-origin} "profile order"
lassign $profiles legacy pqc disabled unknown origin
same [dict get $legacy side] clientside "client profile side"
same [dict get $legacy cipher_kind] suites "suite setting"
same [dict get $legacy ciphers] ECDHE:!RC4 "suite expression"
same [dict get $pqc cipher_kind] group "group setting"
same [dict get $pqc ciphers] /Common/pqc "qualified group path"
same [dict get $pqc post_quantum_groups] X25519MLKEM768 "active group"
same [dict get $disabled ciphers] /Common/pqc "inherited group path"
same [dict get $disabled post_quantum_groups] {} "known empty groups"
foreach key {cipher_kind ciphers post_quantum_groups} {
    same [dict exists $unknown $key] 0 "unresolved setting $key"
}
same [dict get $origin side] serverside "server profile side"
same [dict get $origin cipher_kind] group "server group setting"
same [dict get $origin ciphers] /Common/f5-default "server cipher group path"
puts "Tcl [info patchlevel]: TLS findings verified"
