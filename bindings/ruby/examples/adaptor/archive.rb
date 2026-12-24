# SPDX-License-Identifier: MIT

# Read a virtual server with its pool, its monitors and its iRules from an archive.
#
# The program does not connect to a device, and it changes nothing. The archive must have the
# objects of the example in one folder. The default folder is /Tenant/App.
#
#   ruby archive.rb scf|ucs|qkview PATH [FOLDER]

require "bigip"

Ltm = BigIP::Model::Ltm
Gtm = BigIP::Model::Gtm

format, path, folder = ARGV
abort "usage: archive.rb scf|ucs|qkview PATH [FOLDER]" unless format && path
folder ||= "/Tenant/App"

# Open the archive as a device. The steps after this one are the same for a live device.
driver = BigIP::ArchiveDriver.new(BigIP::Connection.file(path), format: format.to_sym)
device = BigIP::Adaptor.open({ "archive" => driver }).device("archive")

# Load the virtual servers. Follow the links to the pools, the monitors and the iRules.
# The steps after this one use the view, and do not read the archive.
view = device.load(Ltm::Virtual, follow: ["default_pool.monitor", "rules"])
virtual = view.fetch(Ltm::Virtual, "#{folder}/checkout")

# The destination is a BigIP::Endpoint, with an address, a port and a route domain.
puts virtual.destination

# Follow the link to the default pool. The method gives nil if the server has no pool.
pool = virtual.default_pool or abort "#{virtual.name} has no default pool"
puts pool.name

# Show each iRule and its code, in the order in which BIG-IP runs them.
virtual.rules.each { |rule| puts rule.name, rule.definition }

# Show the node of each member. The program did not load the nodes, so it uses only their names.
pool.members.each { |name, member| puts "#{name} #{member.links.node.name}" }

# The monitor rule tells how many monitors must succeed. It also has a link to each monitor.
puts pool.monitor ? pool.monitor.mode : "default"
# A monitor can have one of many kinds. This example shows only the timing of TCP monitors.
pool.monitor&.monitors&.grep(Ltm::MonitorTcp) do |monitor|
  puts "tcp #{monitor.interval} #{monitor.timeout}"
end

# A word of the BIG-IP is a symbol, such as :round_robin. The BIG-IP writes it with a hyphen.
def words(mode) = mode.to_s.tr("_", "-")

# Load the DNS objects of the archive. A wide IP has pools, and a DNS pool has members.
dns = device.load(Gtm::WideipA, Gtm::PoolA)
wide_ip = dns.fetch(Gtm::WideipA, "#{folder}/checkout.example.test")
puts [wide_ip.kind, words(wide_ip.pool_lb_mode), *wide_ip.pools.keys].join(" ")
dns.all(Gtm::PoolA).each_value do |found|
  puts [found.kind, words(found.load_balancing_mode), *found.members.keys].join(" ")
end

# A QKView can leave data out. The method rules then raises an error, and gives no empty list.
# The state of the field tells the difference between no iRules and iRules that are not known.
omitted = view.fetch(Ltm::Virtual, "#{folder}/without-rules").field_state("rules")
puts omitted.state == :unset ? "no rules" : "rules are #{omitted.state}"
