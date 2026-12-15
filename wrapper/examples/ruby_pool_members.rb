# SPDX-License-Identifier: MIT

require "bigip"

path = ARGV.fetch(0)
host = ENV.fetch("BIGIP_HOST")
driver = BigIP::RestDriver.new(
  host: host, username: ENV.fetch("BIGIP_USERNAME"), password: ENV.fetch("BIGIP_PASSWORD"),
  port: Integer(ENV.fetch("BIGIP_REST_PORT", "443"), 10),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1")
)
pool = BigIP::Client.new.adaptor(authority: "site", driver: driver).pool(path)
pool.members.each do |member|
  endpoint = member.endpoint
  fields = endpoint.nil? ? ["-"] : [endpoint.ip, endpoint.route_domain || "-", endpoint.port || "-"]
  puts [member.name, *fields].join(" ")
end
