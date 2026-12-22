# SPDX-License-Identifier: MIT

require "bigip"

values = ARGV.empty? ? ["/Common/App/[2001:db8::1%0]:any", "192.0.2.3:443", "edge.example.net:8443"] : ARGV
BigIP::Endpoint.parse_all(values).each do |endpoint|
  puts [endpoint.to_s, endpoint.address, endpoint.route_domain, endpoint.port].inspect
end
