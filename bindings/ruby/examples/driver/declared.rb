# SPDX-License-Identifier: MIT

# Compare two versions of an application, and make sure that a device can take the change.
#
# The program uses the Declarative API of BIG-IP 21.1. It only reads, and changes nothing. Set
# BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD, then run:
#
#   ruby declared.rb /Common/shop

require "bigip"

# One declaration has all the objects of an application. This one has a pool with one member.
def shop(application, description)
  BigIP::Declaration.new(application, [
    BigIP::DeclaredResource.new(
      "tm:ltm:pool",
      { name: "web", description: description, members: [{ name: "192.0.2.10:80" }] }
    )
  ])
end

abort "usage: declared.rb APPLICATION" unless ARGV.length == 1
application = ARGV.first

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
driver = BigIP::RestDriver.new(connection)

begin
  # Compare the old version with the new one. This step does not use the device.
  plan = BigIP::Declaration.plan(previous: shop(application, "before"), desired: shop(application, "after"))

  # Read the names of the applications on the device, and then the objects of this one.
  list = driver.declared_applications(providers: providers)
  puts [list.device.member, list.device.version, list.device.build].join(" ")
  puts list.applications
  observed = driver.declared_application(application, providers: providers).application
  observed&.resources&.each { |resource| puts "#{resource.kind} #{resource.path}" }

  # Show each property that changes.
  plan.changes.each { |change| puts [change.resource, *change.properties].join(" ") }

  # Compare the plan with the device. A blocker is a reason that the device cannot take the plan.
  check = driver.check_declared(plan, providers: providers)
  puts "ready #{check.ready?}"
  puts check.blockers
  # The device does not show some properties. The program cannot compare them.
  check.comparison&.unconfirmed&.each { |row| puts "#{row.resource} #{row.property}" }
rescue BigIP::BindingError => error
  abort "#{error.code}: #{error.message}"
end
