# SPDX-License-Identifier: MIT

# Show the connections to one port of a device, with their counters.
#
# The program changes nothing. Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD, then run:
#
#   ruby sample_connections.rb 443

require "bigip"

listener_port = Integer(ARGV.fetch(0), 10)

# Connect through HTTPS to iControl REST. The environment has the address and the account.
# Always verify the certificate of a real device. Only the local test server has none.
host = ENV.fetch("BIGIP_HOST")
connection = BigIP::Connection.https(
  "#{host}:#{ENV.fetch('BIGIP_REST_PORT', '443')}", ENV.fetch("BIGIP_USERNAME"),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"),
  ca_file: ENV["BIGIP_CA_FILE"]
)

# The library asks for the password only when it logs in, and does not keep it.
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })
driver = BigIP::RestDriver.new(connection)

begin
  # Read the connection table one time. The device can give a part of a long table, with a warning.
  sample = driver.sample_connections(listener_port, providers: providers)
  device = sample.device
  table = sample.table
  puts [device.member, device.version, device.build].join(" ")
  puts table.warning unless table.warning.nil?

  # A connection has a client side and an origin side. The origin is nil if BIG-IP selected no member.
  table.connections.each do |row|
    puts [row.client.ip, row.client.route_domain || "-", row.listener.ip, table.listener_port].join(" ")
    puts [row.origin.ip, !row.origin.port.nil?].join(" ") unless row.origin.nil?
    # A counter is nil if the device did not give it.
    counters = [row.client_leg.bytes_received, row.origin_leg.bytes_sent, row.origin_leg.packets_received]
    puts counters.map { |value| value&.to_s(10) || "-" }.join(" ")
  end
rescue BigIP::BindingError => error
  abort "#{error.code}: #{error.message}"
end
