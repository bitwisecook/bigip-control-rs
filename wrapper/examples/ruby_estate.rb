# SPDX-License-Identifier: MIT

require "bigip"

path, mode = ARGV
abort "usage: ruby ruby_estate.rb CHECKOUT_FIXTURE.json deploy|rollback" unless path && %w[deploy rollback].include?(mode)

client = BigIP::Client.new # bigip-control-bridge on PATH
estate = client.estate_fixture(path, reject_publication: mode == "rollback")
check = estate.check
abort check.blockers.map(&:reason).join("\n") unless check.ready?

result = mode == "rollback" ? estate.rehearse : estate.deploy
puts result.mode
result.writes.each do |write|
  puts [write.restoring? ? "restore" : "apply", write.object.authority, write.object.path, write.applied?].join(" ")
end
expected = mode == "rollback" ? :rolled_back : :complete
abort "fixture did not reach #{expected}" unless result.mode == expected && result.pending.empty?
