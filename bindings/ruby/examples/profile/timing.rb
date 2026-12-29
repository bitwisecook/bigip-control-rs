# SPDX-License-Identifier: MIT

# Show the counters of an iRule from an answer that you saved in a file.
#
# The program does not connect to a device.
#
#   ruby timing.rb /Common/checkout fixtures/profiler/rule-timing.json

require "bigip"

rule, path = ARGV
raise ArgumentError, "usage: timing.rb RULE STATS.json" unless rule && path

# Read the counters from the JSON text of the answer.
timing = BigIP::RuleTiming.parse(rule, File.read(path, encoding: Encoding::UTF_8))

# Show the number of runs, the smallest number of cycles and the number of aborts of each event.
# A counter is nil if the answer does not have it.
timing.events.each do |row|
  counters = [row.executions, row.min_cycles, row.aborts]
  puts [row.event, *counters.map { |value| value&.to_s(10) || "-" }].join(" ")
end
