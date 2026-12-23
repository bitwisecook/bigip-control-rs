# SPDX-License-Identifier: MIT

require "bigip"

driver = BigIP::RestDriver.new(BigIP::Connection.https(ENV.fetch("BIGIP_HOST"), ENV.fetch("BIGIP_USERNAME"),
                                                          ca_file: ENV["BIGIP_CA_FILE"]))
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })
path = "/mgmt/tm/ltm/virtual"
collection = driver.route(path, providers: providers)
instance = driver.route("#{path}/{resource-id}", ARGV.fetch(0, "/Common/checkout"), providers: providers)

[
  collection.get("$select" => "name,partition,destination,pool", "$top" => 10),
  instance.get
].each { |response| p [response.status, response.body] }

[collection, instance].each do |route|
  response = route.options
  p [response.status, response.header_values("Allow")]
end
