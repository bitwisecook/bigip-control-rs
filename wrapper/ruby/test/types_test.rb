# SPDX-License-Identifier: MIT

require "bigip"

client = BigIP::Client.new
values = ["/Common/App/[2001:db8::1%0]:any", "192.0.2.3:443", "edge.example.net:8443"]
ipv6, ipv4, hostname = client.endpoints(values)
raise "expected a scoped IPv6 address" unless ipv6.ip.ipv6? && ipv6.route_domain == 0
raise "expected a wildcard port" unless ipv6.port == 0 && ipv6.port_spelling == "any"
raise "wrong folder" unless ipv6.partition == "Common" && ipv6.folder.parent.to_s == "/Common"
raise "expected an IPv4 service" unless ipv4.ip.ipv4? && ipv4.port == 443
raise "expected a DNS name" unless hostname.ip.nil? && hostname.address == "edge.example.net"
raise "endpoint text changed" unless [ipv6, ipv4, hostname].map(&:to_s) == values
raise "single endpoint parsing failed" unless client.endpoint(values.first).address == ipv6.address
