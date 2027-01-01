# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Show what AS3 changes for one tenant, and deploy the tenant.
#
# The program needs a BIG-IP with AS3, and the account of an administrator. Without --apply, it
# changes no object of the tenant. With --apply, it changes the device. Set BIGIP_HOST,
# BIGIP_USERNAME and BIGIP_PASSWORD, then run:
#
#   ruby as3_tenant.rb declaration.json Shop [--apply]

require "bigip"

unless ARGV.length == 2 || (ARGV.length == 3 && ARGV[2] == "--apply")
  abort "usage: as3_tenant.rb DECLARATION TENANT [--apply]"
end
file, tenant, apply = ARGV

# Read the declaration from the file. A secret must be a token, for example
# {"secret": "probe", "version": "1"}.
declaration = File.read(file)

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
device = BigIP::Adaptor.open({ "site" => BigIP::RestDriver.new(connection) }, providers: providers).device("site")

begin
  # Make a transaction for one tenant. AS3 owns the full partition of the tenant.
  # The owner is the name of your application. No other owner can change the partition after this.
  change = device.as3_workload(declaration, tenant: tenant, owner: "example-shop")

  # Compare the declaration with the device. AS3 changes no object of the tenant.
  # AS3 keeps a record of the comparison, so the account must have permission to change the device.
  change.compare

  # Show each object that AS3 makes, changes or deletes.
  # AS3 deletes an object that is in the partition and not in the declaration.
  change.tenant_reviews.each do |review|
    puts "AS3 #{review.version}"
    review.changes.each do |item|
      # AS3 encrypts each secret again, so no comparison shows if a secret is another one.
      effect = item.only_secrets? ? "can't compare the secret of" : item.effect
      puts "#{effect} #{item.kind} #{item.path}"
    end
  end

  # Show the reasons that stop the change, and the steps without an undo.
  # A device that the laboratory did not test gives the code bigip.qualify.capability.
  preview = change.preview
  preview.blockers.each { |problem| puts "stopped: #{problem.code}: #{problem.message}" }
  preview.irreversible.each { |step| puts "no undo: #{step.reason}" }

  # Deploy the tenant. The library compares the stored declaration again before the request.
  # A change of a different program after the preview gives an error, and the device stays the same.
  puts "committed: #{change.commit.committed?}" if apply
rescue BigIP::Error => error
  # A refusal of the device is an error with a code.
  abort "#{error.code}: #{error.message}"
end
