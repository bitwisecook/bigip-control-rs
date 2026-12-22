# SPDX-License-Identifier: MIT

require "bigip"

connection = BigIP::Connection.https("127.0.0.1:#{ENV.fetch('BIGIP_REST_FIXTURE_PORT')}", "reader", verify_tls: false)
driver = BigIP::RestDriver.new(connection)
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { "fixture" })
path = "/mgmt/tm/ltm/virtual"
key = "/Tenant/Apps/checkout"
collection = driver.route(path, providers: providers)
instance = driver.route("#{path}/{resource-id}", BigIP::ObjectPath.new(key), providers: providers)
raise "connection credentials leaked" if [driver, providers, instance].any? { |value| value.inspect.include?("fixture") }

reply = collection.get("$select" => "name,partition,destination,pool", "$top" => 10)
raise "invalid collection GET" unless reply.status == 200 && reply.json.fetch("items").first.fetch("name") == "checkout"
raise "incorrect cookies" unless reply.header_values("set-cookie") == ["a=1", "b=2"]

reply = instance.get
raise "invalid instance GET" unless reply.status == 200 && reply.json.fetch("fullPath") == key
raise "instance bytes changed" unless reply.body.start_with?('  {"name": "checkout",') && reply.body.end_with?("}  ")

[collection, instance].each do |route|
  reply = route.options
  raise "invalid OPTIONS" unless reply.status == 204 && reply.header_values("allow") == ["GET, OPTIONS"] && reply.body.empty?
end

begin
  collection.get("$top" => 10, :"$top" => 20)
  raise "accepted repeated query parameter"
rescue ArgumentError
  # The fixture has no exchange for this query, thus the binding must reject it first.
end
