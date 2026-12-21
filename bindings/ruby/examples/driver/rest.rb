# SPDX-License-Identifier: MIT

require "bigip"

driver = BigIP::IControlRest.new(
  host: ENV.fetch("BIGIP_HOST"), username: ENV.fetch("BIGIP_USERNAME"), password: ENV.fetch("BIGIP_PASSWORD")
)
client = BigIP::Client.new
path = "/mgmt/tm/ltm/virtual"
collection = driver.route(client, path)
instance = driver.route(client, "#{path}/{resource-id}", ARGV.fetch(0, "/Common/checkout"))

[
  collection.get("$select" => "name,partition,destination,pool", "$top" => 10),
  instance.get
].each { |response| p [response.status, response.body] }

[collection, instance].each do |route|
  response = route.options
  p [response.status, response.header_values("Allow")]
end
