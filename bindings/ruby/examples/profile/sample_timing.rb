# SPDX-License-Identifier: MIT

require "bigip"

rule = ARGV.fetch(0)
host = ENV.fetch("BIGIP_HOST")
connection = BigIP::Connection.https(
  "#{host}:#{ENV.fetch('BIGIP_REST_PORT', '443')}", ENV.fetch("BIGIP_USERNAME"),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"),
  ca_file: ENV["BIGIP_CA_FILE"]
)
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })
driver = BigIP::RestDriver.new(connection)
begin
  sample = driver.sample_rule_timing(rule, providers: providers)
  device = sample.device
  puts [device.member, device.version, device.build].join(" ")
  puts sample.timing.warning || "-"
  sample.timing.events.each do |row|
    counters = [row.executions, row.min_cycles, row.aborts]
    puts [row.event, *counters.map { |value| value&.to_s(10) || "-" }].join(" ")
  end
rescue BigIP::BindingError => error
  abort "#{error.code}: #{error.message}"
end
