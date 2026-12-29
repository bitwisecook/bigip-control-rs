# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Show the pools of a device from a cache, and then from the device.
#
# The program connects to a device over HTTPS and SSH. It only reads, and it changes nothing. Set
# BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS, then run:
#
#   tclsh cached_drivers.tcl
#
# With BIGIP_TMSH_TRANSPORT=rest, it sends the tmsh commands over iControl REST and does not use SSH.

source [file join [file dirname [info script]] .. connect.tcl]

# Make one driver for each transport. This step does not connect to the device.
set rest [connect::rest]
set tmsh [connect::tmsh [connect::setting BIGIP_TMSH_TRANSPORT ssh]]

# Put the two drivers in a list. A read uses iControl REST first.
# The tmsh driver gives what iControl REST does not have.
set both [::bigip::DriverList new $rest $tmsh]

# Put a cache in front of the list. It keeps each answer for a maximum of five minutes.
# The result is a driver, so you can also put it in another list.
set driver [::bigip::CachedDriver new $both -max_age 300]

# Open the device. The adaptor does not know that the driver has a cache.
set device [connect::device $driver]

# Load the pools two times. The first load reads from the device.
# The second load uses the cache and sends no request.
$device load -kinds ltm::Pool
set view [$device load -kinds ltm::Pool]

# Show each pool. The types and the links are the same as without a cache.
foreach pool [$view all ltm::Pool] {
    puts "[$pool name]: [dict size [$pool members]] members"
}

# Show the age of the data. The view keeps the time at which the device answered.
puts "the data is [expr {[clock seconds] - [$view read_at]}] seconds old"

# Load the pools from the device again. Use this step when the age of the data is important.
# The cache keeps the new answer. A write always reads from the device, so it does not need this step.
set fresh [$device load -kinds ltm::Pool -max_age 0]
puts "the device has [llength [$fresh all ltm::Pool]] pools now"

# Show what the cache holds, and how many answers it gave.
foreach cache [$device caches] {
    puts "[dict get $cache entries] answers kept, [dict get $cache hits] given"
}
