# SPDX-License-Identifier: MIT

# Reads a virtual server with its pool, monitors and iRules from an archive.

require "bigip"
require "bigip/model/gtm"
require "bigip/model/ltm"

format, path, folder = ARGV
abort "usage: archive.rb scf|ucs|qkview PATH [FOLDER]" unless format && path

folder ||= "/Tenant/App"
driver = BigIP::ArchiveDriver.new(BigIP::Connection.file(path), format: format.to_sym)
device = BigIP::Adaptor.open({ "archive" => driver }).device("archive")
view = device.load(kind: "ltm/virtual", follow: ["default-pool.monitor", "rules"])

ltm = BigIP::Model::Ltm
virtual = ltm::Virtual.new(view.fetch(device.key("ltm/virtual", "#{folder}/checkout")))
puts virtual.destination
abort "#{virtual.name} has no default pool" unless virtual.default_pool

pool = ltm::Pool.new(view.fetch(device.key("ltm/pool", virtual.default_pool)))
puts pool.name
virtual.rules.each do |name|
  puts name, view.fetch(device.key("ltm/rule", name))["code"].value
end
pool.members.each { |name, member| puts "#{name} #{member.node}" }
policy = BigIP::MonitorPolicy.parse(pool.monitor || "default")
puts policy.mode
monitors = policy.monitors.map(&:to_s)
# A monitor name does not tell its kind.
view.select { |object| object.key.kind.start_with?("ltm/monitor/") && monitors.include?(object.key.name) }
    .each { |object| puts [object.key.kind.split("/").last, object["interval"].value, object["timeout"].value].join(" ") }

wide_ip = device.key("gtm/wideip/a", "#{folder}/checkout.example.test")
found = device.load(keys: [wide_ip]).fetch(wide_ip)
pools = found.parts.values.map { |pool| pool.key.name }
puts [wide_ip.kind, BigIP::Model::Gtm::WideipA.new(found).pool_lb_mode, *pools].join(" ")
BigIP::Model::Gtm::PoolA.all_in(device.load(kind: "gtm/pool/a")).each_value do |dns|
  members = dns.observation.parts.values.map { |member| member.key.name }
  puts [dns.key.kind, dns.load_balancing_mode, *members].join(" ")
end

# A QKView can leave data out. Then the field is unread, and Virtual#rules raises.
omitted = view.fetch(device.key("ltm/virtual", "#{folder}/without-rules"))["rules"]
puts omitted.state == :unset ? "no rules" : "rules are #{omitted.state}"
