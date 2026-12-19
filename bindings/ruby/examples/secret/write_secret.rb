# SPDX-License-Identifier: MIT

# Writes a secret to one field of an object, and makes sure that the device encrypted it.

require "bigip"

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
driver = BigIP::IControlRest.new(
  host: host, username: ENV.fetch("BIGIP_USERNAME"), password: ENV.fetch("BIGIP_PASSWORD"),
  port: Integer(ENV.fetch("BIGIP_REST_PORT", "443"), 10),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"),
  # The secret checkout-probe is in SHOP_CHECKOUT_PROBE, or in a file with that name.
  secrets: BigIP::ChainSecretResolver.new(
    BigIP::EnvSecretResolver.new(prefix: "SHOP_"), DirectorySecretResolver.new(ENV.fetch("SECRETS_DIRECTORY"))
  )
)
adaptor = BigIP::Client.new.adaptor(driver: driver, authority: "site")
begin
  state = adaptor.write_secret(component, path, field, BigIP::SecretToken.new(secret))
  puts "#{field} of #{component} #{path}: #{state}"
rescue BigIP::SecretError => error
  abort "#{error.reason}: #{error.message}"
end
