# SPDX-License-Identifier: MIT

require "bigip"

format, path, folder = ARGV
raise ArgumentError, "usage: ruby_archive.rb scf|ucs|qkview path [folder]" unless format && path

folder ||= "/Tenant/App"
snapshot = BigIP::Client.new.archive(path, format: format.to_sym)
virtual = snapshot.virtual_server("#{folder}/checkout")
puts virtual.destination
pool = virtual.pool
raise "#{virtual.path} has no default pool" unless pool

puts pool.path
rule = virtual.rules.fetch(0)
puts rule.path
puts rule.source
puts pool.configured_endpoints.fetch(0)
member = pool.members.fetch(0)
puts member.name
puts member.endpoint
puts pool.monitor_policy.mode
monitor = pool.monitors.fetch(0)
puts monitor.type, monitor.interval, monitor.timeout
wide_ip = snapshot.wide_ip("#{folder}/checkout.example.test")
dns_pool = wide_ip.pools.fetch(0)
puts dns_pool.path, wide_ip.record_type, dns_pool.record_type, dns_pool.member_names
omitted = snapshot.virtual_server("#{folder}/without-rules")
puts omitted.observe(:rule_paths).state
