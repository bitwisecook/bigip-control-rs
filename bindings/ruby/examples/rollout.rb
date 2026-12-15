# SPDX-License-Identifier: MIT

require "bigip"

path = ARGV.fetch(0) { abort "usage: ruby ruby_rollout.rb RELEASE.json" }
client = BigIP::Client.new
plan = client.plan_release(BigIP::Release.load(path))
plan.stages.each do |stage|
  stage.allocations.each do |site, allocation|
    weights = allocation.after.map do |entry|
      target = entry.target
      "#{target.path || target.name}:#{entry.basis_points}"
    end
    puts "stage #{stage.number} #{site} #{weights.join(' ')}"
  end
end
