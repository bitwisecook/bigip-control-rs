# SPDX-License-Identifier: MIT

# Read the description of a pool through tmsh, and change it.
#
# The program changes the running configuration, and does not save it. Set BIGIP_HOST,
# BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS, then run:
#
#   ruby tmsh_change.rb /Common/web "Web service"

require "bigip"

raise ArgumentError, "usage: tmsh_change.rb POOL DESCRIPTION" unless ARGV.size == 2

pool, description = ARGV

# The tmsh commands go through SSH. With BIGIP_TMSH_TRANSPORT=rest, they go through iControl REST.
host = ENV.fetch("BIGIP_HOST")
account = ENV.fetch("BIGIP_USERNAME")
connection = if ENV["BIGIP_TMSH_TRANSPORT"] == "rest"
               # Always verify the certificate of a real device. Only the local test server has none.
               insecure = host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"
               https = BigIP::Connection.https("#{host}:#{ENV.fetch('BIGIP_REST_PORT', '443')}", account,
                                                     verify_tls: !insecure, ca_file: ENV["BIGIP_CA_FILE"])
               BigIP::Connection.shell_over_rest(https)
             else
               BigIP::Connection.ssh("#{host}:#{ENV.fetch('BIGIP_SSH_PORT', '22')}", account, ENV.fetch("BIGIP_KNOWN_HOSTS"))
             end
driver = BigIP::TmshDriver.new(connection)

# The library asks for the password only when it logs in, and does not keep it.
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })

# Make a query that reads one pool. Show its description before the change and after it.
query = BigIP::TmshQuery.new("ltm pool", name: pool)
show = lambda do
  driver.read(query, providers: providers).entries.each { |entry| puts "#{pool} has description #{entry['description']}" }
end

# This is the change: one tmsh command that sets the description.
change = BigIP::TmshCommand.new(:modify, "ltm pool", name: pool, arguments: ["description", description])

show.call
begin
  writer = driver.writer(providers: providers)
  # Let the device examine the command first. This finds errors, and changes nothing.
  writer.transaction([change], :validate)
  # Run the command. The new description is then in the running configuration.
  writer.run(change)
rescue BigIP::TmshError => error
  # The delivery tells if the device possibly got the command. Read the pool before a second try.
  abort "#{error.delivery}: #{error.message}"
end
show.call
