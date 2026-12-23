# SPDX-License-Identifier: MIT

require "bigip"
require "bigip/model/ltm"

abort "usage: monitor_timing.rb QUALIFIED_TCP_MONITOR" unless ARGV.length == 1
host = ENV.fetch("BIGIP_HOST")
connection = BigIP::Connection.https(
  "#{host}:#{ENV.fetch('BIGIP_REST_PORT', '443')}", ENV.fetch("BIGIP_USERNAME"),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"),
  ca_file: ENV["BIGIP_CA_FILE"]
)
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })
device = BigIP::Adaptor.open({ "site" => BigIP::RestDriver.new(connection) }, providers: providers).device("site")

key = device.key("ltm/monitor/tcp", ARGV.fetch(0))
observation = device.load(keys: [key]).fetch(key)
abort "#{key.name} is #{observation.presence}" unless observation.present?

monitor = BigIP::Model::Ltm::MonitorTcp.new(observation)
abort "#{key.name} has no timing" unless monitor.interval && monitor.timeout

puts [monitor.interval, monitor.timeout, observation.revision].join(" ")
