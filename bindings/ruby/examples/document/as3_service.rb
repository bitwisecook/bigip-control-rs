# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Show the pool and the certificates of each HTTPS service in an AS3 declaration.
#
# The program reads a file. It does not connect to a device, and it changes nothing.
#
#   ruby as3_service.rb declaration.json

require "bigip"

As3 = BigIP::Document::As3

abort "usage: as3_service.rb declaration.json" unless ARGV.size == 1

# Read the declaration. The library finds each block, each default and each link.
declaration = As3.parse(File.read(ARGV.fetch(0)))

# Show what does not follow the types of AS3. The program continues, because a warning can be
# correct for another version of AS3.
declaration.findings.each { |finding| puts finding }

# Take each HTTPS service, in each application of each tenant.
declaration.all(As3::ServiceHttps).each do |service|
  # The declaration does not have to give the port. Its default is then 443.
  puts "#{service.node}, port #{service.virtual_port}"

  # Follow the link to the pool. It can lead to a pool in the declaration, or to a pool that is
  # already on the device. A service without a pool gives nil.
  pool = service.pool
  puts "  pool #{pool.node}, #{pool.load_balancing_mode}" if pool.is_a?(As3::Pool)

  # The service can use a client SSL profile that is already on the device. The declaration then has
  # no certificate to show.
  tls = service.server_tls
  next unless tls.is_a?(As3::TlsServer)

  # Each entry has a link to a certificate. The certificate has its key beside it. Do not print the
  # key. Only tell if the declaration gives one.
  tls.certificates.each do |entry|
    certificate = entry.certificate
    next unless certificate.is_a?(As3::Certificate)

    puts "  certificate #{certificate.node}, #{certificate.private_key ? 'with' : 'without'} its key"
  end
end
