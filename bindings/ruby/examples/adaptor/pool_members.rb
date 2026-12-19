# SPDX-License-Identifier: MIT

require "bigip"

unless ARGV.length == 1 || (ARGV.length == 2 && ARGV[1] == "--with-monitor")
  abort "usage: ruby_pool_members.rb QUALIFIED_POOL [--with-monitor]"
end
path = ARGV.fetch(0)
host = ENV.fetch("BIGIP_HOST")
driver = BigIP::IControlRest.new(
  host: host, username: ENV.fetch("BIGIP_USERNAME"), password: ENV.fetch("BIGIP_PASSWORD"),
  port: Integer(ENV.fetch("BIGIP_REST_PORT", "443"), 10),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1")
)
pool = BigIP::Client.new.adaptor(authority: "site", driver: driver).pool(path)
configuration = pool.read_configuration if ARGV[1] == "--with-monitor"
members = configuration ? configuration.members : pool.members
members.each do |member|
  endpoint = member.endpoint
  fields = endpoint.nil? ? ["-"] : [endpoint.ip, endpoint.route_domain || "-", endpoint.port || "-"]
  puts [member.name, *fields].join(" ")
end
if configuration
  policy = configuration.monitor_policy
  label = policy.minimum ? "#{policy.mode}:#{policy.minimum}" : policy.mode
  puts "policy #{label}"
  puts "revision #{configuration.revision}"
  policy.monitors.each { |monitor| puts "monitor #{monitor}" }
end
