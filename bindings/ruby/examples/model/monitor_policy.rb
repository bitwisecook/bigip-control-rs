# SPDX-License-Identifier: MIT

# Read the parts of the monitor rule of a pool.
#
# The program does not connect to a device. Give it the text of the rule, or use the example.
#
#   ruby monitor_policy.rb "min 1 of { /Common/tcp /Common/https }"

require "bigip"

expression = ARGV.fetch(0, "min 1 of { /Common/Checkout/tcp /Common/https }")
policy = BigIP::MonitorPolicy.parse(expression)

# The mode tells how BIG-IP uses the monitors. With at_least, the second value is the number of
# monitors that must succeed before a member gets traffic.
puts [policy.mode, policy.minimum].inspect

# Show the partition, the folder and the name of each monitor.
policy.monitors.each do |monitor|
  puts [monitor.partition, monitor.folder.to_s, monitor.name].inspect
end
