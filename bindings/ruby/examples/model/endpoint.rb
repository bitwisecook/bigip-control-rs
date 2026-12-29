# SPDX-License-Identifier: MIT

# Read the address, the route domain and the port of each endpoint.
#
# The program does not connect to a device. It uses its own examples, or the arguments.
#
#   ruby endpoint.rb "/Common/App/[2001:db8::1%0]:any"

require "bigip"

values = ARGV.empty? ? ["/Common/App/[2001:db8::1%0]:any", "192.0.2.3:443", "edge.example.net:8443"] : ARGV

# An address is an IPAddr, or a text if the endpoint has a DNS name. The route domain and the port
# are integers. They are nil if the text does not have them. The word "any" is port 0.
BigIP::Endpoint.parse_all(values).each do |endpoint|
  puts [endpoint.to_s, endpoint.address, endpoint.route_domain, endpoint.port].inspect
end
