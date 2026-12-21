# SPDX-License-Identifier: MIT

require "bigip"

def shop(description, application: "/Common/shop", **settings)
  pool = BigIP::DeclaredResource.new("tm:ltm:pool", { name: "web", description: description })
  BigIP::Declaration.new(application, [pool], settings: settings)
end

def refused(kind)
  yield
  raise "expected #{kind}"
rescue kind => error
  error
end

client = BigIP::Client.new
plan = client.plan_declared(previous: shop("before"), desired: shop("after"))
change = plan.changes.first
raise "wrong plan" unless plan.action == :replace && plan.application == "/Common/shop"
raise "wrong change" unless change.resource == BigIP::DeclaredMember.new("tm:ltm:pool", "web") &&
                            change.action == :update && change.properties == ["description"]

back = client.plan_declared(previous: plan.desired, desired: plan.previous)
raise "wrong opposite plan" unless back.action == :replace
raise "expected a creation" unless client.plan_declared(desired: shop("after")).action == :create
raise "expected a deletion" unless client.plan_declared(previous: shop("after")).action == :delete
raise "expected no request" unless client.plan_declared(previous: shop("a"), desired: shop("a")).action == :unchanged

["shop", "/shop", "/Common/app/shop", "/Common/", ""].each do |path|
  refused(ArgumentError) { shop("after", application: path) }
end
refused(ArgumentError) { shop("after", partition: "Other") }
rule = lambda do |settings|
  BigIP::Declaration.new("/Common/shop", [BigIP::DeclaredResource.new("tm:ltm:rule", { name: "web" }, settings: settings)])
end
loaded = client.plan_declared(previous: rule.call({ fromData: { text: "a" } }), desired: rule.call({ fromData: { text: "b" } }))
raise "wrong setting" unless loaded.changes.first.properties == ["fromData"]
refused(ArgumentError) { rule.call({ kind: "other" }) }
[
  {},
  { previous: shop("after"), desired: shop("after", application: "/Common/other") },
  { previous: shop("after"), desired: shop("after", example: true) }
].each do |pair|
  error = refused(BigIP::BindingError) { client.plan_declared(**pair) }
  raise "wrong code #{error.code}" unless error.code == "bigip.protocol.invalid-request"
end

web = { "kind" => "tm:ltm:pool", "name" => "web" }
declare = ->(kind, properties) { BigIP::Declaration.new("/Common/shop", [BigIP::DeclaredResource.new(kind, properties)]) }
[
  [{}, :no_declaration, {}],
  [{ desired: BigIP::Declaration.new("/Common/shop", []) }, :no_resources, { "application" => "/Common/shop" }],
  [{ desired: declare.call("pool", { name: "web" }) }, :kind, { "kind" => "pool" }],
  [{ desired: declare.call("tm:ltm:pool", { name: "web", generation: 1 }) }, :read_only, web.merge("property" => "generation")]
].each do |pair, reason, fields|
  error = refused(BigIP::DeclarationError) { client.plan_declared(**pair) }
  raise "wrong detail #{error.reason} #{error.fields}" unless error.reason == reason && error.fields == fields
end

raise "wrong rehearsal" unless client.rehearse_declared(plan).comparison.confirmed?
{
  { current: shop("other", application: "/Common/other") } => [:blocked, "NotSent", [:absent], false],
  { fault: :refuse } => [:refused, "Answered", [], false],
  { fault: :lose_response } => [:uncertain, "MaybeDelivered", [], true]
}.each do |options, expected|
  error = refused(BigIP::DeclaredApplyError) { client.rehearse_declared(plan, **options) }
  found = [error.outcome, error.delivery, error.blockers.map(&:reason), !error.observed.nil?]
  raise "wrong failure #{found}" unless found == expected && error.application == "/Common/shop"
end

response = {
  name: "/Common/shop", partition: "Common",
  resources: [{ kind: "tm:ltm:pool", properties: { fullPath: "/Common/shop/web", description: "other" } }]
}
found = client.compare_declared(shop("after"), response)
raise "wrong comparison" unless found.application.resources.first.path == "/Common/shop/web" &&
                                found.comparison.unconfirmed.first.doubt == :different

check = BigIP::DeclaredCheck.new(
  "device" => { "member" => "machineId:one", "version" => "21.1.0", "build" => "0.0.26" }, "ready" => false,
  "blockers" => [
    { "reason" => "missing_partition", "partition" => "Store", "message" => "no Store" },
    { "reason" => "missing_resource", "resource" => { "kind" => "tm:ltm:pool", "name" => "web" }, "message" => "no web" }
  ],
  "comparison" => {
    "missing" => [], "unexpected" => [],
    "unconfirmed" => [{ "kind" => "tm:ltm:pool", "name" => "web", "property" => "monitor", "doubt" => "not_reported" }],
    "incomplete" => true
  }
)
partition, resource = check.blockers
raise "wrong blockers" unless partition.partition == "Store" && resource.resource.to_s == "tm:ltm:pool web"
raise "wrong check" if check.ready? || check.comparison.confirmed? || !check.comparison.incomplete?
raise "wrong doubt" unless check.comparison.unconfirmed.first.doubt == :not_reported
