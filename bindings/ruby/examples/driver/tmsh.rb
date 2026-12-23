# SPDX-License-Identifier: MIT

# Reads a virtual server and each object that it uses with tmsh, over SSH or the REST utility.

require "bigip"
require "bigip/model/ltm"

host = ENV.fetch("BIGIP_HOST")
account = ENV.fetch("BIGIP_USERNAME")
connection = case ENV.fetch("BIGIP_TMSH_TRANSPORT", "ssh")
             when "ssh"
               BigIP::Connection.ssh("#{host}:#{ENV.fetch('BIGIP_SSH_PORT', '22')}", account, ENV.fetch("BIGIP_KNOWN_HOSTS"))
             when "rest"
               insecure = host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"
               https = BigIP::Connection.https("#{host}:#{ENV.fetch('BIGIP_REST_PORT', '443')}", account,
                                                     verify_tls: !insecure, ca_file: ENV["BIGIP_CA_FILE"])
               BigIP::Connection.shell_over_rest(https)
             else
               abort "BIGIP_TMSH_TRANSPORT must be ssh or rest"
             end
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })
device = BigIP::Adaptor.open({ host => BigIP::TmshDriver.new(connection) }, providers: providers).device(host)

ltm = BigIP::Model::Ltm
key = device.key("ltm/virtual", ARGV.fetch(0, "/Common/checkout"))
virtual = ltm::Virtual.new(device.load(keys: [key]).fetch(key))
destination = BigIP::Endpoint.parse(virtual.destination)

# One load reads the pool and the iRules, by name.
rules = (virtual.rules || []).map { |name| device.key("ltm/rule", name) }
pool_key = virtual.default_pool && device.key("ltm/pool", virtual.default_pool)
used = device.load(keys: [*rules, *pool_key])
pool = pool_key && ltm::Pool.new(used.fetch(pool_key))
policy = pool&.monitor && BigIP::MonitorPolicy.parse(pool.monitor)
# This program knows that its monitors are TCP monitors. A monitor name does not tell its kind.
monitors = (policy ? policy.monitors : []).map { |name| device.key("ltm/monitor/tcp", name.to_s) }
timing = monitors.empty? ? [] : device.load(keys: monitors).map { |object| ltm::MonitorTcp.new(object) }

puts JSON.generate(
  destination: { address: destination.address.to_s, routeDomain: destination.route_domain, port: destination.port },
  rules: rules.map { |rule| { path: rule.name, source: used.fetch(rule)["code"].value } },
  pool: pool && {
    path: pool.name,
    members: pool.members.map do |name, member|
      { name: name, address: member.address || File.basename(member.node), port: Integer(name[/\d+\z/], 10) }
    end,
    monitorMode: policy&.mode,
    monitors: timing.map do |monitor|
      { path: monitor.name, type: "tcp", interval: monitor.interval, timeout: monitor.timeout }
    end
  }
)
