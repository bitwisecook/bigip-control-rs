# SPDX-License-Identifier: MIT

# Reads a pool and writes a secret through a driver that uses the HTTP client of Ruby.

require "bigip"
require_relative "net_http_driver"

abort "usage: driver.rb POOL HTTP_MONITOR SECRET" unless ARGV.size == 3

pool, monitor, secret = ARGV
host = ENV.fetch("BIGIP_HOST")
http = NetHttpDriver.new(
  host: host, port: Integer(ENV.fetch("BIGIP_REST_PORT", "443"), 10),
  username: ENV.fetch("BIGIP_USERNAME"), password: ENV.fetch("BIGIP_PASSWORD"),
  ca_file: ENV["BIGIP_CA_FILE"]
)
providers = BigIP::Providers.journal(ENV.fetch("BIGIP_JOURNAL"),
                                    secrets: BigIP::EnvSecretResolver.new(prefix: "SHOP_"))
connection = BigIP::Connection.exchange(http, verifies_tls: true)
device = BigIP::Adaptor.open({ "site" => BigIP::RestDriver.new(connection) }, providers: providers).device("site")
begin
  pool_key = device.key("ltm/pool", pool)
  backend = device.load(keys: [pool_key]).get(pool_key)
  raise ArgumentError, "pool #{pool} is unavailable" unless backend&.presence == :present

  puts "#{pool} has #{backend.parts.size} members"
  tx = device.transaction
  tx.secret(device.key("ltm/monitor/http", monitor), ["password"], BigIP::SecretToken.new(secret))
  outcome = tx.accept_irreversible.commit
  puts "password of ltm monitor http #{monitor}: #{outcome.committed? ? "committed" : "unchanged"}"
rescue BigIP::Error => error
  abort "#{error.code}: #{error.message}"
end
