# SPDX-License-Identifier: MIT

# Create an HTTPS virtual server, change it and remove it.
#
# The program uses a simulated device, so it needs no address and no password. It changes only the
# objects that it creates.

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)]} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

set server /Common/192.0.2.21:8080
set pool /Common/shop
set tls /Common/shop-tls
set listener /Common/shop-https

proc commit {tx} {
    set outcome [$tx commit -timeout 30000]
    if {![$outcome committed]} {error "the device did not commit the change"}
}

proc create {device} {
    global server pool tls listener
    # Put all the objects in one transaction. The device creates all of them, or none.
    set tx [$device transaction -request-id shop-create]

    # The pool sends the traffic to one web server.
    set edit [$tx create ltm::Pool $pool -load_balancing_mode round-robin]
    $edit add members $server -address 192.0.2.21 -ratio 1

    # The client SSL profile has the site name that a browser asks for.
    # It uses the certificate and key of its parent profile, which each device has.
    $tx create ltm::ProfileClientSsl $tls -server_name shop.example.test

    # The virtual server receives the HTTPS traffic and sends it to the pool.
    set edit [$tx create ltm::Virtual $listener \
        -destination /Common/192.0.2.10:443 -ip_protocol tcp -default_pool $pool]
    # The profile is for the connections from the clients.
    $tx add [list ltm/virtual/profiles $tls [$edit ref]] {context clientside}

    # Read the device, then make sure that nothing blocks the change. The preview writes nothing.
    $tx load
    set preview [$tx preview]
    if {![dict get $preview ready]} {error "not ready: [dict get $preview blockers]"}
    # Write the change.
    commit $tx
}

proc show {device} {
    global pool tls listener
    # Read the virtual server again, and follow its link to the pool.
    set view [$device load -keys [list [$device ref ltm/virtual $listener]] -follow default-pool]
    set virtual [$view find ltm::Virtual $listener]
    # Read the client SSL profile.
    set profiles [$device load -keys [list [$device ref ltm/profile/client-ssl $tls]]]
    set profile [$profiles find ltm::ProfileClientSsl $tls]
    # Each line has the address, the site name, and the web server with its ratio.
    dict for {name member} [[$virtual default_pool] members] {
        puts "[[$virtual destination] text] [$profile server_name] -> $name ratio [$member ratio]"
    }
}

proc change {device} {
    global server pool tls
    # Change the site name of the profile and the ratio of the member, in one transaction.
    set tx [$device transaction -request-id shop-change]
    [$tx edit [$device ref ltm/profile/client-ssl $tls]] configure -server_name store.example.test
    [[$tx edit [$device ref ltm/pool $pool]] part members $server] configure -ratio 3
    commit $tx
}

proc remove {device} {
    global pool tls listener
    # Delete the virtual server first, because it uses the profile and the pool.
    set tx [$device transaction -request-id shop-remove]
    $tx delete [$device ref ltm/virtual $listener]
    $tx delete [$device ref ltm/profile/client-ssl $tls]
    $tx delete [$device ref ltm/pool $pool]
    commit $tx
}

# The simulated device has one pool, which belongs to another application.
set simulator [::bigip::FixtureDevice new /Common/other [dict create /Common/web9:80 1]]
set connection [::bigip::Connection fixture $simulator]
set driver [::bigip::RestDriver new $connection]
set adaptor [::bigip::Adaptor open [dict create edge $driver]]
try {
    set device [$adaptor device edge]
    create $device
    show $device
    change $device
    show $device
    remove $device
    # Read the names again. Only the pool of the other application stays.
    set left [list {*}[$device names ltm::Virtual] {*}[$device names ltm::Pool]]
    puts "After the removal: [lmap ref $left {lindex $ref 1}]"
} finally {
    $adaptor destroy
    $driver destroy
    $connection destroy
    $simulator destroy
}
