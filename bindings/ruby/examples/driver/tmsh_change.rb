# SPDX-License-Identifier: MIT

# Reads the description of a pool through tmsh, and changes it.

require "bigip"

raise ArgumentError, "usage: tmsh_change.rb POOL DESCRIPTION" unless ARGV.size == 2

pool, description = ARGV
host = ENV.fetch("BIGIP_HOST")
account = ENV.fetch("BIGIP_USERNAME")
connection = if ENV["BIGIP_TMSH_TRANSPORT"] == "rest"
               insecure = host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"
               https = BigIP::Connection.https("#{host}:#{ENV.fetch('BIGIP_REST_PORT', '443')}", account,
                                                     verify_tls: !insecure, ca_file: ENV["BIGIP_CA_FILE"])
               BigIP::Connection.shell_over_rest(https)
             else
               BigIP::Connection.ssh("#{host}:#{ENV.fetch('BIGIP_SSH_PORT', '22')}", account, ENV.fetch("BIGIP_KNOWN_HOSTS"))
             end
driver = BigIP::TmshDriver.new(connection)
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })
query = BigIP::TmshQuery.new("ltm pool", name: pool)
show = lambda do
  driver.read(query, providers: providers).entries.each { |entry| puts "#{pool} has description #{entry['description']}" }
end
change = BigIP::TmshCommand.new(:modify, "ltm pool", name: pool, arguments: ["description", description])

show.call
begin
  writer = driver.writer(providers: providers)
  writer.transaction([change], :validate) # the device finds the errors, and changes nothing
  writer.run(change)
rescue BigIP::TmshError => error
  abort "#{error.delivery}: #{error.message}"
end
show.call
