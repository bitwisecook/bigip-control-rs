# SPDX-License-Identifier: MIT

require "bigip"

format, path = ARGV
driver = BigIP::ArchiveDriver.new(BigIP::Connection.file(path), format: format.to_sym)
device = BigIP::Adaptor.open({ "fixture" => driver }).device("fixture")
ltm = BigIP::Model::Ltm
key = ltm::Pool.ref("/Tenant/App/unresolved")
missing = ltm::Virtual.ref("/Tenant/App/missing")
view = device.load(key, missing)
resolved, unknown = view.fetch(key).members.values
raise "wrong resolved pool member" unless resolved.address == BigIP::Address.parse("192.0.2.31")
# A QKView can leave data out, so a missing address is not known there.
missing_state = format == "qkview" ? :unread : :unset
unless unknown.name == "/Tenant/App/unknown:8443" && unknown.observation["address"].state == missing_state
  raise "the archive assigned an address to an unresolved member"
end
raise "wrong authority" unless view.authority == "fixture"
raise "the archive supplied an absent object" unless view[missing].nil?

load File.expand_path("../../examples/adaptor/archive.rb", __dir__)
