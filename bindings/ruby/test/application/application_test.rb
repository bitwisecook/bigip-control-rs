# SPDX-License-Identifier: MIT

require "bigip"

client = BigIP::Client.new
release = BigIP::Release.load(ARGV.fetch(0))
plan = client.plan_release(release)
raise "wrong release identity" unless plan.application == "checkout" && plan.blue_revision != plan.green_revision
first, second = plan.stages
raise "unexpected stages" unless plan.stages.size == 2 && !first.promotion? && second.promotion?

canary = first.allocations.fetch("east")
raise "unexpected canary ingress" unless canary.ingress.path.name == "checkout" && !first.allocations.key?("west")
raise "unexpected canary weights" unless canary.before.map(&:basis_points) == [10_000, 0] &&
                                         canary.after.map(&:basis_points) == [9_500, 500]
raise "missing typed path" unless canary.after.last.target.path.name == "checkout-green"
raise "missing typed stage steps" unless first.steps.all? { |step| step.id.path.partition == "Common" }
raise "west did not promote" unless second.allocations.fetch("west").after.last.basis_points == 10_000

release.rollout = {strategy: :blue_green}
direct = client.plan_release(release)
raise "direct promotion produced extra stages" unless direct.stages.size == 1 && direct.stages.first.promotion?

release.rollout = {strategy: :canary, stages: [{west: 0}]}
begin
  client.plan_release(release)
  raise "invalid release was accepted"
rescue BigIP::BindingError => e
  raise unless e.code == "bigip.protocol.invalid-request"
end
