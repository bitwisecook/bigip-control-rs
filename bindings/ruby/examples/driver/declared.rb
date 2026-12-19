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

application, option = ARGV
host = ENV.fetch("BIGIP_HOST")
driver = BigIP::IControlRest.new(
  host: host, username: ENV.fetch("BIGIP_USERNAME"), password: ENV.fetch("BIGIP_PASSWORD"),
  port: Integer(ENV.fetch("BIGIP_REST_PORT", "443"), 10),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1")
)
client = BigIP::Client.new
appliance = client.adaptor(authority: "site", driver: driver)
begin
  plan = client.plan_declared(previous: shop(application, "before"), desired: shop(application, "after"))
  if option == "--apply"
    applied = appliance.apply_declared(plan, only_writer: true)
    puts "#{applied.application} #{applied.action}"
    exit
  end

  list = appliance.declared_applications
  puts [list.device.member, list.device.version, list.device.build].join(" ")
  puts list.applications
  observed = appliance.declared_application(application).application
  observed&.resources&.each { |resource| puts "#{resource.kind} #{resource.path}" }
  plan.changes.each { |change| puts [change.resource, *change.properties].join(" ") }
  check = appliance.check_declared(plan)
  puts "ready #{check.ready?}"
  puts check.blockers
  check.comparison&.unconfirmed&.each { |row| puts "#{row.resource} #{row.property}" }
rescue BigIP::BindingError => error
  abort "#{error.code}: #{error.message}"
end
