# SPDX-License-Identifier: MIT

require "bigip"

host = ENV.fetch("BIGIP_HOST")
driver = BigIP::SshDriver.new(
  host: host, username: ENV.fetch("BIGIP_USERNAME"), password: ENV.fetch("BIGIP_PASSWORD"),
  known_hosts: ENV.fetch("BIGIP_KNOWN_HOSTS"), port: Integer(ENV.fetch("BIGIP_SSH_PORT", "22"), 10)
)
appliance = BigIP::Client.new.adaptor(driver: driver, authority: host)
virtual = appliance.virtual_server(ARGV.fetch(0, "/Common/checkout"))
destination = virtual.destination
pool = virtual.pool

puts JSON.generate(
  destination: { address: destination.address.to_s,
                 routeDomain: destination.route_domain, port: destination.port },
  rules: virtual.rules.map { |rule| { path: rule.path.to_s, source: rule.source } },
  pool: pool && {
    path: pool.path.to_s,
    members: pool.members.map do |member|
      { name: member.name, address: member.endpoint&.address&.to_s, port: member.endpoint&.port }
    end,
    monitorMode: pool.monitor_policy.mode,
    monitors: pool.monitors.map do |monitor|
      { path: monitor.path.to_s, type: monitor.type, interval: monitor.interval, timeout: monitor.timeout }
    end
  }
)
