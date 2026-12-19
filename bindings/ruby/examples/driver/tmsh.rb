# SPDX-License-Identifier: MIT

require "bigip"

host = ENV.fetch("BIGIP_HOST")
username = ENV.fetch("BIGIP_USERNAME")
password = ENV.fetch("BIGIP_PASSWORD")
driver = case ENV.fetch("BIGIP_TMSH_TRANSPORT", "ssh")
         when "ssh"
           BigIP::SshDriver.new(
             host: host, username: username, password: password,
             known_hosts: ENV.fetch("BIGIP_KNOWN_HOSTS"), port: Integer(ENV.fetch("BIGIP_SSH_PORT", "22"), 10)
           )
         when "rest"
           BigIP::IControlRest.new(
             host: host, username: username, password: password,
             port: Integer(ENV.fetch("BIGIP_REST_PORT", "443"), 10),
             verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1")
           ).tmsh
         else
           abort "BIGIP_TMSH_TRANSPORT must be ssh or rest"
         end
appliance = BigIP::Client.new.adaptor(driver: driver, authority: host)
virtual = appliance.virtual_server(ARGV.fetch(0, "/Common/checkout")).read_configuration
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
