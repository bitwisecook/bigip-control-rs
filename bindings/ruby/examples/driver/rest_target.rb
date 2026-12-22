# SPDX-License-Identifier: MIT

require "bigip"

pool = ARGV.fetch(0, "/Common/app/pool")
template = "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}"
puts BigIP::RestRoute.request_target(
  template, pool, "/Common/2001:db8::1%7.443",
  query: { name: "a & b", "$select" => "fullPath,generation" }
)
