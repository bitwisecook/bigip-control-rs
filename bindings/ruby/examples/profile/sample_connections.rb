# SPDX-License-Identifier: MIT

require "bigip"

listener_port = Integer(ARGV.fetch(0), 10)
host = ENV.fetch("BIGIP_HOST")
driver = BigIP::IControlRest.new(
  host: host, username: ENV.fetch("BIGIP_USERNAME"), password: ENV.fetch("BIGIP_PASSWORD"),
  port: Integer(ENV.fetch("BIGIP_REST_PORT", "443"), 10),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1")
)
appliance = BigIP::Client.new.adaptor(authority: "site", driver: driver)
begin
  sample = appliance.sample_connections(listener_port)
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
