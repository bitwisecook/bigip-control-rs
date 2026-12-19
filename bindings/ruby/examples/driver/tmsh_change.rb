# SPDX-License-Identifier: MIT

# Reads the description of a pool through tmsh, and changes it.

require "bigip"

raise ArgumentError, "usage: tmsh_change.rb POOL DESCRIPTION" unless ARGV.size == 2

pool, description = ARGV
host = ENV.fetch("BIGIP_HOST")
account = { host: host, username: ENV.fetch("BIGIP_USERNAME"), password: ENV.fetch("BIGIP_PASSWORD") }
driver = if ENV["BIGIP_TMSH_TRANSPORT"] == "rest"
           BigIP::IControlRest.new(
             port: Integer(ENV.fetch("BIGIP_REST_PORT", "443"), 10),
             verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"), **account
           )
         else
           BigIP::SshDriver.new(port: Integer(ENV.fetch("BIGIP_SSH_PORT", "22"), 10),
                                known_hosts: ENV.fetch("BIGIP_KNOWN_HOSTS"), **account)
         end
adaptor = BigIP::Client.new.adaptor(driver: driver, authority: "site")
query = BigIP::TmshQuery.new("ltm pool", name: pool)
show = lambda do
  adaptor.tmsh(query).entries.each { |entry| puts "#{pool} has description #{entry['description']}" }
end
change = BigIP::TmshCommand.new(:modify, "ltm pool", name: pool, arguments: ["description", description])

show.call
begin
  writer = adaptor.tmsh_writer
  writer.transaction([change], :validate) # the device finds the errors, and changes nothing
  writer.run(change)
rescue BigIP::TmshError => error
  abort "#{error.delivery}: #{error.message}"
end
show.call
