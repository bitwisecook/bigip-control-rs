# SPDX-License-Identifier: MIT

# Show the encoded iControl REST path of one member of a pool.
#
# The program does not connect to a device. Give it the name of a pool, or use the example.
#
#   ruby rest_target.rb /Common/app/pool

require "bigip"

pool = ARGV.fetch(0, "/Common/app/pool")
template = "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}"

# The name of a member can have characters that a path cannot have, such as "/" and "%".
# The library encodes them, and also the query.
puts BigIP::RestRoute.request_target(
  template, pool, "/Common/2001:db8::1%7.443",
  query: { name: "a & b", "$select" => "fullPath,generation" }
)
