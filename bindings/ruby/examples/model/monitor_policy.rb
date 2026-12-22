# SPDX-License-Identifier: MIT

require "bigip"

expression = ARGV.fetch(0, "min 1 of { /Common/Checkout/tcp /Common/https }")
policy = BigIP::MonitorPolicy.parse(expression)
puts [policy.mode, policy.minimum].inspect
policy.monitors.each do |monitor|
  puts [monitor.partition, monitor.folder.to_s, monitor.name].inspect
end
