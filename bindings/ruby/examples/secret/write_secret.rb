# SPDX-License-Identifier: MIT

# Writes a secret to one field of an object, and makes sure that the device encrypted it.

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
host = ENV.fetch("BIGIP_HOST")
account = ENV.fetch("BIGIP_USERNAME")
http = NetHttpDriver.new(
  host: host, port: Integer(ENV.fetch("BIGIP_REST_PORT", "443"), 10),
  username: account, password: ENV.fetch("BIGIP_PASSWORD"), ca_file: ENV["BIGIP_CA_FILE"]
)
connection = BigIP::Connection.exchange(http, verifies_tls: true)
resolver = BigIP::ChainSecretResolver.new(
  BigIP::EnvSecretResolver.new(prefix: "SHOP_"), DirectorySecretResolver.new(ENV.fetch("SECRETS_DIRECTORY"))
)
providers = BigIP::Providers.journal(ENV.fetch("BIGIP_JOURNAL"), secrets: resolver)
device = BigIP::Adaptor.open({ "site" => BigIP::RestDriver.new(connection) }, providers: providers).device("site")
begin
  tx = device.transaction
  tx.secret(device.key(component.tr(" ", "/"), path), [field], BigIP::SecretToken.new(secret))
  outcome = tx.accept_irreversible.commit
  puts "#{field} of #{component} #{path}: #{outcome.committed? ? "committed" : "unchanged"}"
rescue BigIP::Error => error
  abort "#{error.code}: #{error.message}"
end
