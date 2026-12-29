# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Show the certificate and the key of each client SSL profile of a virtual server.
#
# The program reads a UCS archive. It does not connect to a device, and it changes nothing.
#
#   ruby certificate_path.rb backup.ucs /Shop/checkout

require "bigip"

Ltm = BigIP::Model::Ltm

archive, name = ARGV
abort "usage: certificate_path.rb ARCHIVE VIRTUAL_SERVER" unless ARGV.length == 2

# Open the archive as a device. A live device uses the same steps after this one.
driver = BigIP::ArchiveDriver.new(BigIP::Connection.file(archive), format: :ucs)
device = BigIP::Adaptor.open({ "backup" => driver }).device("backup")

# Load the virtual servers and all the objects on the two paths.
# This is the only step that reads. The steps after it use the view.
view = device.load(Ltm::Virtual, follow: ["profiles.cert_key_chain.cert", "profiles.cert_key_chain.key"])
server = view[Ltm::Virtual, name] or abort "#{archive} has no virtual server #{name}"

# A virtual server can have many profiles, for example TCP and HTTP.
# Use only the client SSL profiles, because they hold the certificates for clients.
server.profiles.of(Ltm::ProfileClientSsl).each do |profile|
  # A profile can have more than one pair, for example one for RSA and one for ECDSA.
  profile.cert_key_chain.each_value do |entry|
    # Follow the links to the certificate and to the key.
    certificate = entry.cert
    key = entry.key
    next unless certificate && key

    # Show the serial number. The library reads it from the certificate file.
    puts "certificate #{certificate.name} #{certificate.serial_number}"

    # Compare the public key of the certificate with the public key of the key.
    # A key with a passphrase gives an error, because the archive does not show its public key.
    begin
      puts certificate.matches?(key) ? "the pair matches" : "the pair does not match"
    rescue BigIP::Error => error
      puts "no answer: #{error.code}"
    end
  end
end
