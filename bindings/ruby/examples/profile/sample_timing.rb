# SPDX-License-Identifier: MIT

require "bigip"

rule = ARGV.fetch(0)
host = ENV.fetch("BIGIP_HOST")
driver = BigIP::IControlRest.new(
  host: host, username: ENV.fetch("BIGIP_USERNAME"), password: ENV.fetch("BIGIP_PASSWORD"),
  port: Integer(ENV.fetch("BIGIP_REST_PORT", "443"), 10),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1")
)
appliance = BigIP::Client.new.adaptor(authority: "site", driver: driver)
begin
  sample = appliance.rule(rule).sample_timing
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
