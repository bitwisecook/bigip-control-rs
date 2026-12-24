# SPDX-License-Identifier: MIT

require "bigip"

verb, template, *arguments = ARGV
unless template && %w[GET HEAD OPTIONS].include?(verb)
  abort "usage: inspect_rest.rb GET|HEAD|OPTIONS TEMPLATE [KEY ...] [-- NAME=VALUE ...]"
end

separator = arguments.index("--")
keys = separator ? arguments[0...separator] : arguments
query = {}
(separator ? arguments[(separator + 1)..] : []).each do |argument|
  name, equals, value = argument.partition("=")
  abort "Supply each query argument once as NAME=VALUE" if name.empty? || equals.empty? || query.key?(name)

  query[name] = value
end

host = ENV.fetch("BIGIP_HOST")
connection = BigIP::Connection.https(
  "#{host}:#{ENV.fetch('BIGIP_REST_PORT', '443')}", ENV.fetch("BIGIP_USERNAME"),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"),
  ca_file: ENV["BIGIP_CA_FILE"]
)
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })
driver = BigIP::RestDriver.new(connection)
route = driver.route(template, *keys, providers: providers)
response = case verb
           when "GET" then route.get(query)
           when "HEAD" then route.head(query)
           when "OPTIONS" then route.options(query)
           end

$stdout.binmode
puts "HTTP #{response.status}"
response.headers.each { |name, value| puts "#{name}: #{value}" }
puts
$stdout.write(response.body)
