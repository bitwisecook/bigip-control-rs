# SPDX-License-Identifier: MIT

# Show the address and the port of each member of a pool.
#
# The program reads one pool from a device. It changes nothing. Set BIGIP_HOST, BIGIP_USERNAME and
# BIGIP_PASSWORD, then run:
#
#   ruby pool_members.rb /Common/backend

require "bigip"

Pool = BigIP::Model::Ltm::Pool

unless ARGV.length == 1 || (ARGV.length == 2 && ARGV[1] == "--with-monitor")
  abort "usage: pool_members.rb QUALIFIED_POOL [--with-monitor]"
end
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

# One load reads the pool with its members, thus all the data has one revision.
pool = device.load(Pool.ref(path))[Pool, path] or abort "#{path} is not present"

# The driver can be unable to prove that the list is complete. Do not show such a list.
abort "the member list of #{path} is not known" unless pool.field_state("members").known?

pool.members.sort.each do |name, member|
  # The device can leave the address out. The name of the node is frequently the address.
  address = member.address || BigIP::Address.parse(File.basename(member.links.node.name))
  puts [name, address.ip, address.route_domain || "-", name[/[:.](\w+)\z/, 1]].join(" ")
rescue IPAddr::Error
  # The node has a host name, and its address is not known here.
  puts "#{name} -"
end

if ARGV[1] == "--with-monitor"
  # The rule tells how many monitors must succeed before a member gets traffic.
  rule = pool.monitor
  puts "policy #{rule ? [rule.mode, rule.minimum].compact.join(':') : 'default'}"
  puts "revision #{pool.observation.revision}"
  # The program did not load the monitors. The names are in the rule.
  rule&.monitors&.names&.each { |monitor| puts "monitor #{monitor}" }
end
