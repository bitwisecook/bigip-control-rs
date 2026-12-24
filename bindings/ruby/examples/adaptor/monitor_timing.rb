# SPDX-License-Identifier: MIT

# Show the interval and the timeout of a TCP monitor.
#
# The program reads one object from a device. It changes nothing. Set BIGIP_HOST, BIGIP_USERNAME and
# BIGIP_PASSWORD, then run:
#
#   ruby monitor_timing.rb /Common/tcp-check

require "bigip"

MonitorTcp = BigIP::Model::Ltm::MonitorTcp

abort "usage: monitor_timing.rb QUALIFIED_TCP_MONITOR" unless ARGV.length == 1
path = ARGV.fetch(0)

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
device = BigIP::Adaptor.open({ "site" => BigIP::RestDriver.new(connection) }, providers: providers).device("site")

# Read only this monitor. The view gives nil if the device does not have it.
monitor = device.load(MonitorTcp.ref(path))[MonitorTcp, path] or abort "#{path} is not present"

# Both values are in seconds. A monitor of BIG-IP normally has both.
abort "#{path} has no timing" unless monitor.interval && monitor.timeout

# The revision goes up when a person changes the monitor on the device.
puts [monitor.interval, monitor.timeout, monitor.observation.revision].join(" ")
