# SPDX-License-Identifier: MIT

# Read a virtual server and each object that it uses with tmsh, and show them as JSON.
#
# The program changes nothing. Set BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS,
# then run:
#
#   ruby tmsh.rb /Common/checkout

require "bigip"
require "json"

Ltm = BigIP::Model::Ltm

# The tmsh commands go through SSH. With BIGIP_TMSH_TRANSPORT=rest, they go through iControl REST.
host = ENV.fetch("BIGIP_HOST")
account = ENV.fetch("BIGIP_USERNAME")
connection = case ENV.fetch("BIGIP_TMSH_TRANSPORT", "ssh")
             when "ssh"
               BigIP::Connection.ssh("#{host}:#{ENV.fetch('BIGIP_SSH_PORT', '22')}", account, ENV.fetch("BIGIP_KNOWN_HOSTS"))
             when "rest"
               # Always verify the certificate of a real device. Only the local test server has none.
               insecure = host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"
               https = BigIP::Connection.https("#{host}:#{ENV.fetch('BIGIP_REST_PORT', '443')}", account,
                                               verify_tls: !insecure, ca_file: ENV["BIGIP_CA_FILE"])
               BigIP::Connection.shell_over_rest(https)
             else
               abort "BIGIP_TMSH_TRANSPORT must be ssh or rest"
             end

# The library asks for the password only when it logs in, and does not keep it.
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })
device = BigIP::Adaptor.open({ host => BigIP::TmshDriver.new(connection) }, providers: providers).device(host)

# Load the virtual server. The view has the names of its iRules and its pool, and not the objects.
path = ARGV.fetch(0, "/Common/checkout")
virtual = device.load(Ltm::Virtual.ref(path)).fetch(Ltm::Virtual, path)
destination = virtual.destination

# Load the iRules and the pool by name, in one step. The argument follow would load every iRule and
# every pool of the device.
rules = virtual.rules.names.map { |name| Ltm::Rule.ref(name) }
pool_name = virtual.links.default_pool.name
used = device.load(rules, *(pool_name && Ltm::Pool.ref(pool_name)))
pool = pool_name && used.fetch(Ltm::Pool, pool_name)

# This program knows that its monitors are TCP monitors. The name of a monitor does not tell its kind.
monitors = (pool&.monitor ? pool.monitor.monitors.names : []).map { |name| Ltm::MonitorTcp.ref(name) }
timing = monitors.empty? ? [] : device.load(monitors).all(Ltm::MonitorTcp).values

puts JSON.generate(
  destination: { address: destination.address.to_s, routeDomain: destination.route_domain, port: destination.port },
  rules: rules.map { |rule| { path: rule.name, source: used.fetch(rule).definition } },
  pool: pool && {
    path: pool.name,
    # The device can leave the address out. The name of the node is frequently the address.
    members: pool.members.map do |name, member|
      { name: name, address: (member.address || File.basename(member.links.node.name)).to_s,
        port: Integer(name[/\d+\z/], 10) }
    end,
    # The mode tells how many monitors must succeed before a member gets traffic.
    monitorMode: pool.monitor&.mode,
    monitors: timing.map do |monitor|
      { path: monitor.name, type: "tcp", interval: monitor.interval, timeout: monitor.timeout }
    end
  }
)
