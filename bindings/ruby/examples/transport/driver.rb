# SPDX-License-Identifier: MIT

# Read a pool and write the password of a monitor through the HTTP client of Ruby.
#
# The program changes one HTTP monitor on the device. Set BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD,
# BIGIP_JOURNAL and SHOP_CHECKOUT_PROBE, then run:
#
#   ruby driver.rb /Common/backend /Common/probe checkout-probe

require "bigip"
require_relative "net_http_driver"

Ltm = BigIP::Model::Ltm

abort "usage: driver.rb POOL HTTP_MONITOR SECRET" unless ARGV.size == 3

pool, monitor, secret = ARGV

# Make the HTTP client. It logs in to the device and verifies its certificate.
host = ENV.fetch("BIGIP_HOST")
http = NetHttpDriver.new(
  host: host, port: Integer(ENV.fetch("BIGIP_REST_PORT", "443"), 10),
  username: ENV.fetch("BIGIP_USERNAME"), password: ENV.fetch("BIGIP_PASSWORD"),
  ca_file: ENV["BIGIP_CA_FILE"]
)

# The journal keeps the state of the change on the disk, so a new process can continue it.
# The resolver gets the value of a secret from an environment variable with the prefix SHOP_.
providers = BigIP::Providers.journal(ENV.fetch("BIGIP_JOURNAL"),
                                    secrets: BigIP::EnvSecretResolver.new(prefix: "SHOP_"))

# Give the client to the library. The library then sends each iControl REST request through it.
connection = BigIP::Connection.exchange(http, verifies_tls: true)
device = BigIP::Adaptor.open({ "site" => BigIP::RestDriver.new(connection) }, providers: providers).device("site")

begin
  # Read the pool. The members come with it, in one load.
  backend = device.load(Ltm::Pool.ref(pool)).fetch(Ltm::Pool, pool)
  puts "#{pool} has #{backend.members.size} members"

  # Set the password to the name of a secret. The library gets the value just before the send,
  # and never writes it to the journal or to an error.
  tx = device.transaction
  tx.secret(Ltm::MonitorHttp.ref(monitor), ["password"], BigIP::SecretToken.new(secret))

  # The device does not show a password, so the library cannot restore the old one.
  # Accept that, and commit.
  outcome = tx.accept_irreversible.commit
  puts "password of ltm monitor http #{monitor}: #{outcome.committed? ? "committed" : "unchanged"}"
rescue BigIP::Error => error
  # The code tells the reason, for example a pool that does not exist.
  abort "#{error.code}: #{error.message}"
end
