# SPDX-License-Identifier: MIT

# Show how many CPU cycles each event of an iRule uses.
#
# The program changes nothing. Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD, then run:
#
#   ruby sample_timing.rb /Common/checkout

require "bigip"

rule = ARGV.fetch(0)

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
  # Read the counters of the iRule one time. The answer also has the device that gave them.
  sample = driver.sample_rule_timing(rule, providers: providers)
  device = sample.device
  puts [device.member, device.version, device.build].join(" ")
  puts sample.timing.warning || "-"

  # Show the number of runs, the smallest number of cycles and the number of aborts of each event.
  # A counter is nil if the device did not give it.
  sample.timing.events.each do |row|
    counters = [row.executions, row.min_cycles, row.aborts]
    puts [row.event, *counters.map { |value| value&.to_s(10) || "-" }].join(" ")
  end
rescue BigIP::BindingError => error
  abort "#{error.code}: #{error.message}"
end
