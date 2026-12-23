# SPDX-License-Identifier: MIT

require "bigip"

listener_port = Integer(ARGV.fetch(0), 10)
host = ENV.fetch("BIGIP_HOST")
connection = BigIP::Connection.https(
  "#{host}:#{ENV.fetch('BIGIP_REST_PORT', '443')}", ENV.fetch("BIGIP_USERNAME"),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"),
  ca_file: ENV["BIGIP_CA_FILE"]
)
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })
driver = BigIP::RestDriver.new(connection)
begin
  sample = driver.sample_connections(listener_port, providers: providers)
  device = sample.device
  table = sample.table
  puts [device.member, device.version, device.build].join(" ")
  puts table.warning unless table.warning.nil?
  table.connections.each do |row|
    puts [row.client.ip, row.client.route_domain || "-", row.listener.ip, table.listener_port].join(" ")
    puts [row.origin.ip, !row.origin.port.nil?].join(" ") unless row.origin.nil?
    counters = [row.client_leg.bytes_received, row.origin_leg.bytes_sent, row.origin_leg.packets_received]
    puts counters.map { |value| value&.to_s(10) || "-" }.join(" ")
  end
rescue BigIP::BindingError => error
  abort "#{error.code}: #{error.message}"
end
