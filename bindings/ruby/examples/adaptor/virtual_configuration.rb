# SPDX-License-Identifier: MIT

require "bigip"
require "bigip/model/ltm"

unless ARGV.length == 1 || (ARGV.length == 2 && ARGV[1] == "--tmsh")
  abort "usage: virtual_configuration.rb QUALIFIED_VIRTUAL [--tmsh]"
end
host = ENV.fetch("BIGIP_HOST")
connection = BigIP::Connection.https(
  "#{host}:#{ENV.fetch('BIGIP_REST_PORT', '443')}", ENV.fetch("BIGIP_USERNAME"),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"),
  ca_file: ENV["BIGIP_CA_FILE"]
)
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })
driver = if ARGV[1] == "--tmsh"
           BigIP::TmshDriver.new(BigIP::Connection.shell_over_rest(connection))
         else
           BigIP::RestDriver.new(connection)
         end
device = BigIP::Adaptor.open({ "site" => driver }, providers: providers).device("site")

key = device.key("ltm/virtual", ARGV.fetch(0))
observation = device.load(keys: [key]).fetch(key)
abort "#{key.name} is #{observation.presence}" unless observation.present?

virtual = BigIP::Model::Ltm::Virtual.new(observation)
rules = virtual.rules || [] # raises if the device gave a rule without its folder
endpoint = BigIP::Endpoint.parse(virtual.destination)
puts [endpoint.address, endpoint.route_domain || "-", endpoint.port || "-", observation.revision || "-"].join(" ")
puts "pool #{virtual.default_pool || '-'}"
rules.each { |rule| puts "rule #{rule}" }
