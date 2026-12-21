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

policy = client.monitor_policy("min 1 of { /Common/Checkout/tcp /Common/https }")
raise "expected a quorum policy" unless policy.mode == :at_least && policy.minimum == 1
raise "wrong monitor names" unless policy.monitors.map(&:name) == %w[tcp https]
raise "wrong monitor folder" unless policy.monitors.first.folder.to_s == "/Common/Checkout"
raise "expected to inherit" unless client.monitor_policy("default").mode == :inherit
raise "expected no explicit monitors" unless client.monitor_policy("none").monitors.empty?
raise "expected all monitors" unless client.monitor_policy("/Common/tcp and /Common/https").mode == :all_of
begin
  client.monitor_policy("min 2 of { /Common/tcp }")
  raise "accepted an impossible quorum"
rescue BigIP::BindingError => e
  raise unless e.code == "bigip.protocol.invalid-request"
end

binary_response = BigIP::RestResponse.new(
  "status" => 200, "headers" => [], "encoding" => "base64", "body" => "AP8="
)
raise "incorrect binary response" unless binary_response.body.bytes == [0, 255]

driver = BigIP::SshDriver.new(host: "host.test", username: "reader", password: "example-secret",
                             known_hosts: "/fixture/known_hosts")
adaptor = client.adaptor(driver: driver, authority: "east")
raise "inspect exposed SSH credentials" if [driver, adaptor].any? { |object| object.inspect.include?("example-secret") }
raise "wrong adaptor authority" unless adaptor.virtual_server("/Common/checkout").id.authority == "east"

driver = BigIP::IControlRest.new(host: "host.test", username: "reader", password: "example-secret")
route = driver.route(client, "/mgmt/tm/ltm/virtual")
raise "incorrect route preview" unless route.request_target(name: "a & b") == "/mgmt/tm/ltm/virtual?name=a%20%26%20b"
begin
  route.request_target({ name: "first", "name" => "second" })
  raise "accepted repeated query keys"
rescue ArgumentError
  # A symbol and a string give the same query name.
end
