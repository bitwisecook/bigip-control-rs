# SPDX-License-Identifier: MIT

require "bigip"

unless ARGV.length == 2
  abort "usage: connected_preview.rb MANIFEST_ARCHIVE_JSON EAST_SCF"
end

# Reuse the manifest from the checkout fixture. Supply a reader for east.
# The same method accepts a primary REST or tmsh driver from a connected host.
manifest = JSON.parse(File.read(ARGV[0], encoding: "UTF-8")).fetch("manifest")
east = BigIP::ArchiveDriver.new(BigIP::Connection.file(ARGV[1]), format: :scf)
preview = BigIP::Estate.preview(manifest, drivers: { "east" => east })

# The saved east objects satisfy the request. Authorities without a reader
# have blocked steps. Each failed read gives an object and a diagnostic.
preview.steps.each do |step|
  puts "#{step.id.authority} #{step.id.kind} #{step.action}"
end
preview.diagnostics.each do |diagnostic|
  puts "#{diagnostic.object.authority} #{diagnostic.code} #{diagnostic.delivery}"
end
