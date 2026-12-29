# SPDX-License-Identifier: MIT

require "bigip"
require "tmpdir"

manifest = JSON.parse(File.read(ARGV.fetch(0), encoding: "UTF-8")).fetch("manifest")
checkout = ARGV.fetch(1)
east = BigIP::ArchiveDriver.new(BigIP::Connection.file(checkout), format: :scf)
missing = BigIP::ArchiveDriver.new(BigIP::Connection.file("#{checkout}.missing"), format: :scf)

Dir.mktmpdir("bigip-ruby-estate-preview") do |dir|
  journal = File.join(dir, "journal")
  providers = BigIP::Providers.journal(journal, credentials: ->(*) { raise "an archive asked for credentials" })
  preview = BigIP::Estate.preview(manifest, drivers: { east: east, dns: missing },
                                  providers: providers, timeout: 5)
  raise "wrong result type" unless preview.is_a?(BigIP::EstatePreview)
  raise "read-only preview opened a journal" if File.exist?(journal)

  east_steps, other_steps = preview.steps.partition { |step| step.id.authority == "east" }
  raise "east projections lost" if east_steps.empty? || east_steps.any? { |step| step.action != :already_satisfied }
  raise "unread step became writable" if other_steps.empty? || other_steps.any? { |step| step.action != :blocked }
  raise "dependency order was lost" unless preview.steps.last.activation? && !preview.steps.last.requires.empty?
  raise "diagnostic count differs from blocked steps" unless preview.diagnostics.size == other_steps.size
  raise "wrong typed diagnostics" unless preview.diagnostics.all? do |item|
    item.is_a?(BigIP::EstateReadDiagnostic) && item.object.authority != "east" &&
      item.code == "bigip.read.failed" && item.delivery == :"not-sent" && !item.message.empty?
  end
  raise "lost missing file taxonomy" unless preview.diagnostics.any? do |item|
    item.object.authority == "dns" && item.classification == :"not-found"
  end
end

without_readers = BigIP::Estate.preview(manifest, drivers: {})
raise "no readers proved any field" unless without_readers.steps.all? { |step| step.action == :blocked }
raise "missing reader taxonomy changed" unless without_readers.diagnostics.all? do |item|
  item.classification == :unsupported && item.delivery == :"not-sent"
end

requests = []
connection = BigIP::Connection.exchange do |request|
  requests << request.target
  [500, {}, "{}"]
end
begin
  BigIP::Estate.preview(manifest, drivers: { north: BigIP::RestDriver.new(connection) })
  raise "unknown authority was accepted"
rescue BigIP::BindingError => failure
  raise "wrong unknown-authority error" unless failure.message.include?("unknown authority north")
end
raise "unknown authority reached its reader" unless requests.empty?

begin
  BigIP::Estate.preview(manifest, drivers: { east: BigIP::ListDriver.new([east], rule: :ordered) })
  raise "composed driver was accepted"
rescue TypeError => failure
  raise unless failure.message.include?("one REST, tmsh or archive driver")
end

begin
  BigIP::Estate.preview(manifest, drivers: { east: east, "east" => east })
  raise "duplicate canonical authority was accepted"
rescue BigIP::InvalidError => failure
  raise unless failure.code == "bigip.adaptor.duplicate"
end

puts "Ruby connected estate preview and read-only refusals verified"
