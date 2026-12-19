# SPDX-License-Identifier: MIT

require "bigip"

abort "usage: ruby_monitor_timing.rb QUALIFIED_TCP_MONITOR" unless ARGV.length == 1
host = ENV.fetch("BIGIP_HOST")
driver = BigIP::IControlRest.new(
  host: host, username: ENV.fetch("BIGIP_USERNAME"), password: ENV.fetch("BIGIP_PASSWORD"),
  port: Integer(ENV.fetch("BIGIP_REST_PORT", "443"), 10),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1")
)
monitor = BigIP::Client.new.adaptor(authority: "site", driver: driver).monitor(ARGV.fetch(0))
timing = monitor.read_timing
puts [timing.interval, timing.timeout, timing.revision].join(" ")
