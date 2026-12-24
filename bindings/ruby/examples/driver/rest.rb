# SPDX-License-Identifier: MIT

# Read virtual servers through the routes of iControl REST, and show the methods of each route.
#
# The program changes nothing. Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD, then run:
#
#   ruby rest.rb /Common/checkout

require "bigip"

# Connect through HTTPS. The library asks for the password only when it logs in, and does not keep it.
driver = BigIP::RestDriver.new(BigIP::Connection.https(ENV.fetch("BIGIP_HOST"), ENV.fetch("BIGIP_USERNAME"),
                                                          ca_file: ENV["BIGIP_CA_FILE"]))
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })

# A template has the parameters of a route. The library encodes the name of the virtual server.
path = "/mgmt/tm/ltm/virtual"
collection = driver.route(path, providers: providers)
instance = driver.route("#{path}/{resource-id}", ARGV.fetch(0, "/Common/checkout"), providers: providers)

# Read one page of the collection, and then one virtual server.
[
  collection.get("$select" => "name,partition,destination,pool", "$top" => 10),
  instance.get
].each { |response| p [response.status, response.body] }

# An OPTIONS request changes nothing. The device answers with the methods that the route permits.
[collection, instance].each do |route|
  response = route.options
  p [response.status, response.header_values("Allow")]
end
