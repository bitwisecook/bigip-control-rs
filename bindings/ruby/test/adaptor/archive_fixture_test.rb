# SPDX-License-Identifier: MIT

require "bigip"

format, path = ARGV
archive = BigIP::Client.new.archive(path, format: format.to_sym, authority: "fixture")
pool = archive.pool(BigIP::ObjectPath.new("/Tenant/App/unresolved"))
resolved, unknown = pool.members
unless resolved.endpoint.ip == IPAddr.new("192.0.2.31") && resolved.pool.equal?(pool)
  raise "wrong resolved pool member"
end
unless unknown.name == "/Tenant/App/unknown:8443" && unknown.endpoint.nil?
  raise "the archive assigned an address to an unresolved member"
end
raise "wrong authority" unless pool.id.authority == "fixture"
raise "wrong archive binding" unless pool.adaptor.equal?(archive) && pool.archive.equal?(archive)

begin
  archive.virtual_server("/Tenant/App/missing").destination
  raise "the archive supplied an absent destination"
rescue BigIP::ProjectionUnavailable => error
  raise unless error.state == :unknown && error.property == "destination"
end

load File.expand_path("../../examples/adaptor/archive.rb", __dir__)
