# SPDX-License-Identifier: MIT

require "bigip"
require "tempfile"

path = ARGV.fetch(0)
client = BigIP::Client.new
estate = client.estate_fixture(path)
publication = estate.preview.last
raise "expected a typed activation step" unless publication.activation? && publication.action == :create
raise "missing typed prerequisite" unless publication.requires.first.path.folder.to_s == "/Common"
raise "publication path wrong" unless publication.id.path.name == "checkout.example.net"

raise "valid fixture blocked" unless estate.check.ready? && estate.check.blockers.empty?
deployed = estate.deploy
raise "publication did not complete" unless deployed.mode == :complete && deployed.pending.empty?
raise "publication order wrong" unless deployed.writes.last.object.kind == :wide_ip

rejected = client.estate_fixture(path, reject_publication: true).rehearse
raise "expected a complete rollback" unless rejected.mode == :rolled_back && rejected.pending.empty? && rejected.failure
forward = rejected.writes.select { |write| write.applied? && !write.restoring? }
restored = rejected.writes.select(&:restoring?)
raise "compensation order wrong" unless restored.map(&:object) == forward.reverse.map(&:object)
raise "rollback did not restore absence" unless rejected.observed.all? { |item| item.state == :versioned_absent }

Tempfile.create(["unknown-estate", ".json"]) do |fixture|
  document = JSON.parse(File.read(path))
  document["observed"] = []
  fixture.write(JSON.generate(document))
  fixture.flush
  check = client.estate_fixture(fixture.path).check
  raise "unknown baselines passed preflight" if check.ready? || check.blockers.empty?
end

missing_path = BigIP::ObjectIdentity.new(authority: "dns", partition: "Common",
                                        kind: :wide_ip, name: "checkout.example.net")
raise "unqualified authority name was interpreted as a path" unless missing_path.path.nil?
missing_path.name = "/Other/checkout.example.net"
raise "cross-partition name was interpreted as a path" unless missing_path.path.nil?
