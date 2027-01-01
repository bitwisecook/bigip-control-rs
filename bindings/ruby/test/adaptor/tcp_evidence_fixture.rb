# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "bigip"

def assert(condition)
  raise "TCP evidence assertion failed" unless condition
end

def assert_raises(type, code = nil)
  yield
  raise "expected #{type}"
rescue type => error
  assert(error.code == code) if code
end

authority, ca_file = ARGV
connection = BigIP::Connection.https(authority, "reader", ca_file: ca_file)
driver = BigIP::TmshDriver.new(BigIP::Connection.shell_over_rest(connection))
providers = BigIP::Providers.in_memory(credentials: lambda do |_authority, account|
  assert(account == "reader")
  "fixture"
end)
expected = BigIP::DeviceIdentity.new("member" => "baseMac:02:00:00:00:00:01", "version" => "21.1.0.4", "build" => "0.0.3")
tuple = BigIP::TcpTuple.new(client: BigIP::Endpoint.parse("192.0.2.1%0:51000"),
                            listener: BigIP::Endpoint.parse("192.0.2.2%0:443"))
owner = BigIP::TcpOwnerScope.new(group: "/Common/floating", local: "/Common/local",
                                 members: ["/Common/local", "/Common/peer"])
listener = { virtual_server: "/Common/listener", virtual_address: "/Common/192.0.2.2" }
local = BigIP::TcpListenerScope.new(**listener)
floating = BigIP::TcpListenerScope.new(**listener, owner: owner)

exact = driver.exact_tcp_connection(expected, tuple, providers: providers, timeout: 5)
assert(exact.match == :absent && exact.count.zero? && exact.connection.nil?)
scoped = driver.owned_tcp_connection(expected, tuple, owner, providers: providers, timeout: 5)
assert(scoped.match == :ambiguous && scoped.count == 2 && scoped.connection.nil?)
sample = driver.listener_tcp_connection(expected, tuple, local, providers: providers, timeout: 5)
selected = driver.listener_tcp_connection(expected, tuple, floating, providers: providers, timeout: 5)
assert(selected.match == :unique && selected.connection.translated_source == BigIP::Endpoint.parse("198.51.100.10%0:62000"))

assert_raises(BigIP::StaleError, "bigip.preview.incomplete-baseline") do
  driver.listener_tcp_connection(expected, tuple, local, providers: providers, timeout: 5)
end
duplicates = BigIP::TcpOwnerScope.new(group: owner.group, local: owner.local, members: [owner.local, owner.local])
assert_raises(BigIP::InvalidError) { driver.owned_tcp_connection(expected, tuple, duplicates, providers: providers) }
invalid = BigIP::TcpTuple.new(client: tuple.client, listener: BigIP::Endpoint.parse("192.0.2.2:443"))
assert_raises(ArgumentError) { driver.exact_tcp_connection(expected, invalid, providers: providers) }

assert([sample.device.member, sample.device.version, sample.device.build] ==
       [expected.member, expected.version, expected.build])
assert(sample.query.client == tuple.client && sample.query.listener == tuple.listener)
assert(sample.observed_at.utc? && sample.observed_at.to_i.positive?)
assert(sample.match == :unique && sample.count == 1)
assert(sample.connection.client_side.client == BigIP::Endpoint.parse("192.0.2.1:51000"))
assert(sample.connection.translated_source.nil?)
assert(sample.connection.origin == BigIP::Endpoint.parse("198.51.100.20:8443"))
assert(sample.frozen? && sample.observed_at.frozen? && sample.connection.frozen? && sample.connection.client_side.frozen?)
puts "TCP evidence verified"
