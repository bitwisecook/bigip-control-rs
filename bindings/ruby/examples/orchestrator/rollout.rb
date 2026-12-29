# SPDX-License-Identifier: MIT

# Show how a release moves the traffic of two sites to a new version, one stage at a time.
#
# The program only plans the release. It does not connect to a device.
#
#   ruby rollout.rb fixtures/estate/checkout-two-site-release.json

require "bigip"

path = ARGV.fetch(0) { abort "usage: rollout.rb RELEASE.json" }

# Read the release from the file, and calculate its stages.
plan = BigIP::Release.load(path).plan

# Each stage gives a new share of the traffic to each target. 10000 basis points are all the traffic.
plan.stages.each do |stage|
  stage.allocations.each do |site, allocation|
    weights = allocation.after.map do |entry|
      target = entry.target
      "#{target.path || target.name}:#{entry.basis_points}"
    end
    puts "stage #{stage.number} #{site} #{weights.join(' ')}"
  end
end
