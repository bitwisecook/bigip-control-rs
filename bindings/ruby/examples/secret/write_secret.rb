# SPDX-License-Identifier: MIT

# Write a secret to one field of an object, and make sure that the device encrypted it.
#
# The program changes one object on the device. Set BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD,
# BIGIP_JOURNAL and SECRETS_DIRECTORY, then run:
#
#   ruby write_secret.rb "ltm monitor http" /Common/probe password checkout-probe

require "bigip"
require_relative "../transport/net_http_driver"

# A resolver for secrets that another program, such as Vault Agent, writes to files.
class DirectorySecretResolver
  def initialize(directory)
    @directory = directory
  end

  def resolve(lookup)
    path = File.join(@directory, lookup.location)
    File.binread(path).delete_suffix("\n") if File.file?(path)
  end
end

raise ArgumentError, "usage: write_secret.rb COMPONENT OBJECT FIELD SECRET" unless ARGV.size == 4

component, path, field, secret = ARGV

# Make the HTTP client. It verifies the certificate of the device.
host = ENV.fetch("BIGIP_HOST")
account = ENV.fetch("BIGIP_USERNAME")
http = NetHttpDriver.new(
  host: host, port: Integer(ENV.fetch("BIGIP_REST_PORT", "443"), 10),
  username: account, password: ENV.fetch("BIGIP_PASSWORD"), ca_file: ENV["BIGIP_CA_FILE"]
)
connection = BigIP::Connection.exchange(http, verifies_tls: true)

# Look for the secret in the environment first, and then in the directory.
resolver = BigIP::ChainSecretResolver.new(
  BigIP::EnvSecretResolver.new(prefix: "SHOP_"), DirectorySecretResolver.new(ENV.fetch("SECRETS_DIRECTORY"))
)

# The journal keeps the state of the change on the disk, so a new process can continue it.
providers = BigIP::Providers.journal(ENV.fetch("BIGIP_JOURNAL"), secrets: resolver)
device = BigIP::Adaptor.open({ "site" => BigIP::RestDriver.new(connection) }, providers: providers).device("site")

begin
  # Set the field to the name of the secret. The library gets the value just before the send,
  # and never writes it to the journal or to an error.
  tx = device.transaction
  tx.secret(device.key(component.tr(" ", "/"), path), [field], BigIP::SecretToken.new(secret))

  # The device does not show a secret, so the library cannot restore the old one.
  # Accept that, and commit. The library then reads the field, and makes sure that it is encrypted.
  outcome = tx.accept_irreversible.commit
  puts "#{field} of #{component} #{path}: #{outcome.committed? ? "committed" : "unchanged"}"
rescue BigIP::Error => error
  # The code tells the reason, for example a secret that no resolver has.
  abort "#{error.code}: #{error.message}"
end
