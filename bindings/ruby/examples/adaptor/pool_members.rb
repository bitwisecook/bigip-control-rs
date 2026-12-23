# SPDX-License-Identifier: MIT

require "bigip"
require "bigip/model/ltm"

unless ARGV.length == 1 || (ARGV.length == 2 && ARGV[1] == "--with-monitor")
  abort "usage: pool_members.rb QUALIFIED_POOL [--with-monitor]"
end
host = ENV.fetch("BIGIP_HOST")
connection = BigIP::Connection.https(
  "#{host}:#{ENV.fetch('BIGIP_REST_PORT', '443')}", ENV.fetch("BIGIP_USERNAME"),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"),
  ca_file: ENV["BIGIP_CA_FILE"]
)
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })
device = BigIP::Adaptor.open({ "site" => BigIP::RestDriver.new(connection) }, providers: providers).device("site")

# One load reads the pool with its members.
key = device.key("ltm/pool", ARGV.fetch(0))
observation = device.load(keys: [key]).fetch(key)
abort "#{key.name} is #{observation.presence}" unless observation.present?

abort "the member list of #{key.name} is not known" unless observation["members"].known?

pool = BigIP::Model::Ltm::Pool.new(observation)
pool.members.sort.each do |name, member|
  # The node has the address in its name if the device does not give the address.
  text, route_domain = (member.field_state("address")&.value || File.basename(member.node)).split("%")
  port = name[/[:.](\w+)\z/, 1]
  puts [name, IPAddr.new(text), route_domain || "-", port].join(" ")
rescue IPAddr::Error
  puts "#{name} -"
end
if ARGV[1] == "--with-monitor"
  policy = BigIP::MonitorPolicy.parse(pool.monitor || "default")
  puts "policy #{[policy.mode, policy.minimum].compact.join(':')}"
  puts "revision #{observation.revision}"
  policy.monitors.each { |monitor| puts "monitor #{monitor}" }
end
