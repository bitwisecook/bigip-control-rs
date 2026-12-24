# SPDX-License-Identifier: MIT

# Show the destination, the default pool and the iRules of a virtual server.
#
# The program reads one object from a device. It changes nothing. Set BIGIP_HOST, BIGIP_USERNAME and
# BIGIP_PASSWORD, then run:
#
#   ruby virtual_configuration.rb /Common/frontend

require "bigip"

Virtual = BigIP::Model::Ltm::Virtual

unless ARGV.length == 1 || (ARGV.length == 2 && ARGV[1] == "--tmsh")
  abort "usage: virtual_configuration.rb QUALIFIED_VIRTUAL [--tmsh]"
end
path = ARGV.fetch(0)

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

# The connection reads through iControl REST. With --tmsh, the same connection runs tmsh commands.
# The steps after this one are the same for both.
driver = if ARGV[1] == "--tmsh"
           BigIP::TmshDriver.new(BigIP::Connection.shell_over_rest(connection))
         else
           BigIP::RestDriver.new(connection)
         end
device = BigIP::Adaptor.open({ "site" => driver }, providers: providers).device("site")
virtual = device.load(Virtual.ref(path))[Virtual, path] or abort "#{path} is not present"

# Get the iRules before the first output. If the device gives a rule without its folder,
# this step raises an error, and the program shows no incomplete result.
rules = virtual.rules.names

# The destination is a BigIP::Endpoint, with an address, a port and a route domain.
listener = virtual.destination or abort "#{path} has no destination"
puts [listener.address, listener.route_domain || "-", listener.port || "-",
      virtual.observation.revision || "-"].join(" ")

# The program did not load the pool and the iRules. The state of a link gives the name.
puts "pool #{virtual.links.default_pool.name || '-'}"
rules.each { |rule| puts "rule #{rule}" }
