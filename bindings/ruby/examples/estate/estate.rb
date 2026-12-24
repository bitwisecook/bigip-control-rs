# SPDX-License-Identifier: MIT

# Change an application on more than one device, and show what happens when one device refuses.
#
# The program uses devices in memory, and changes no real device. The file has the application.
# preview shows the steps. deploy runs them. rollback runs them, and the DNS device refuses the last
# step.
#
#   ruby estate.rb fixtures/estate/checkout-rehearsal.json preview|deploy|rollback

require "bigip"

path, mode = ARGV
abort "usage: estate.rb CHECKOUT_FIXTURE.json preview|deploy|rollback" unless path && %w[preview deploy rollback].include?(mode)

estate = BigIP::EstateFixture.new(path, reject_publication: mode == "rollback")

# A preview sends nothing. It shows each step with its device and its object.
if mode == "preview"
  estate.preview.each do |step|
    puts [step.action, step.id.authority, step.id.path || step.id.name].join(" ")
  end
  exit
end

# Examine the full plan before the first change. A blocker is a reason that the plan cannot run.
check = estate.check
abort check.blockers.map(&:reason).join("\n") unless check.ready?

# Run the plan. If a device refuses a step, the library puts back the old values on the other devices.
result = mode == "rollback" ? estate.rehearse : estate.deploy
puts result.mode
result.writes.each do |write|
  puts [write.restoring? ? "restore" : "apply", write.object.authority, write.object.path || write.object.name, write.applied?].join(" ")
end

# Make sure that no change stays half done.
expected = mode == "rollback" ? :rolled_back : :complete
abort "fixture did not reach #{expected}" unless result.mode == expected && result.pending.empty?
