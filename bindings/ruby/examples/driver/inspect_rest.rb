# SPDX-License-Identifier: MIT

# Send one read request to a route of iControl REST, and show the full answer.
#
# The program permits only GET, HEAD and OPTIONS, so it changes nothing. Set BIGIP_HOST,
# BIGIP_USERNAME and BIGIP_PASSWORD, then run:
#
#   ruby inspect_rest.rb GET "/mgmt/tm/ltm/virtual/{resource-id}" /Common/checkout

require "bigip"

verb, template, *arguments = ARGV
unless template && %w[GET HEAD OPTIONS].include?(verb)
  abort "usage: inspect_rest.rb GET|HEAD|OPTIONS TEMPLATE [KEY ...] [-- NAME=VALUE ...]"
end

# The arguments before "--" are the values of the parameters. Those after it are the query.
separator = arguments.index("--")
keys = separator ? arguments[0...separator] : arguments
query = {}
(separator ? arguments[(separator + 1)..] : []).each do |argument|
  name, equals, value = argument.partition("=")
  abort "Supply each query argument once as NAME=VALUE" if name.empty? || equals.empty? || query.key?(name)

  query[name] = value
end

# Connect through HTTPS to iControl REST. The environment has the address and the account.
# Always verify the certificate of a real device. Only the local test server has none.
host = ENV.fetch("BIGIP_HOST")
connection = BigIP::Connection.https(
  "#{host}:#{ENV.fetch('BIGIP_REST_PORT', '443')}", ENV.fetch("BIGIP_USERNAME"),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"),
  ca_file: ENV["BIGIP_CA_FILE"]
)

# The library asks for the password only when it logs in, and does not keep it.
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })

# Send the request. The library encodes the values of the parameters.
driver = BigIP::RestDriver.new(connection)
route = driver.route(template, *keys, providers: providers)
response = case verb
           when "GET" then route.get(query)
           when "HEAD" then route.head(query)
           when "OPTIONS" then route.options(query)
           end

# Show the answer without a change. A status such as 404 is also an answer, and raises no error.
$stdout.binmode
puts "HTTP #{response.status}"
response.headers.each { |name, value| puts "#{name}: #{value}" }
puts
$stdout.write(response.body)
