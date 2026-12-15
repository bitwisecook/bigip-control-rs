# SPDX-License-Identifier: MIT

require "bigip"

abort "usage: ruby_virtual_configuration.rb QUALIFIED_VIRTUAL" unless ARGV.length == 1
host = ENV.fetch("BIGIP_HOST")
driver = BigIP::RestDriver.new(
  host: host, username: ENV.fetch("BIGIP_USERNAME"), password: ENV.fetch("BIGIP_PASSWORD"),
  port: Integer(ENV.fetch("BIGIP_REST_PORT", "443"), 10),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1")
)
virtual = BigIP::Client.new.adaptor(authority: "site", driver: driver).virtual_server(ARGV.fetch(0))
readback = virtual.read_configuration
endpoint = readback.destination
puts [endpoint.address, endpoint.route_domain || "-", endpoint.port || "-", readback.revision].join(" ")
puts "pool #{readback.pool&.path || '-'}"
readback.rules.each { |rule| puts "rule #{rule.path}" }
