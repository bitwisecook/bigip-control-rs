# SPDX-License-Identifier: MIT

require "bigip"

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
host = ENV.fetch("BIGIP_HOST")
connection = BigIP::Connection.https(
  "#{host}:#{ENV.fetch('BIGIP_REST_PORT', '443')}", ENV.fetch("BIGIP_USERNAME"),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1"),
  ca_file: ENV["BIGIP_CA_FILE"]
)
providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })
driver = BigIP::RestDriver.new(connection)
begin
  plan = BigIP::Declaration.plan(previous: shop(application, "before"), desired: shop(application, "after"))
  list = driver.declared_applications(providers: providers)
  puts [list.device.member, list.device.version, list.device.build].join(" ")
  puts list.applications
  observed = driver.declared_application(application, providers: providers).application
  observed&.resources&.each { |resource| puts "#{resource.kind} #{resource.path}" }
  plan.changes.each { |change| puts [change.resource, *change.properties].join(" ") }
  check = driver.check_declared(plan, providers: providers)
  puts "ready #{check.ready?}"
  puts check.blockers
  check.comparison&.unconfirmed&.each { |row| puts "#{row.resource} #{row.property}" }
rescue BigIP::BindingError => error
  abort "#{error.code}: #{error.message}"
end
