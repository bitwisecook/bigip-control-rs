# SPDX-License-Identifier: MIT

require "bigip"

rule, path = ARGV
raise ArgumentError, "usage: ruby_timing.rb RULE STATS.json" unless rule && path

timing = BigIP::Client.new.parse_rule_timing(rule, File.read(path, encoding: Encoding::UTF_8))
timing.events.each do |row|
  counters = [row.executions, row.min_cycles, row.aborts]
  puts [row.event, *counters.map { |value| value&.to_s(10) || "-" }].join(" ")
end
