# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "bigip"
ENV["PATH"] = ""

def load_view(path)
  driver = BigIP::ArchiveDriver.new(BigIP::Connection.file(path))
  BigIP::Adaptor.open({"archive" => driver}).device("archive").load(
    "sys/file/ssl-cert", "ltm/profile/client-ssl", "ltm/profile/server-ssl",
    "ltm/cipher/group", "ltm/cipher/rule"
  )
end

def equal(actual, expected)
  raise "Expected #{expected.inspect}, found #{actual.inspect}" unless actual == expected
end

archive, scf = ARGV
report = load_view(archive).certificate_findings
GC.start
equal(report.certificates.size, 4)
equal(report.unread, [])
leaf, issuer = report.certificates.values_at(1, 2)
equal([leaf.path, leaf.position], ["/Common/www.crt", 1])
equal([leaf.expires_at.to_i, leaf.expires_at.nsec, leaf.expires_at.utc?], [1804895999, 0, true])
equal(leaf.subject, "CN=www.example.test,O=Example,C=AU")
raise "Missing issuer name" unless leaf.issuer.include?("Example Issuing CA")
equal(leaf.key.to_a, ["ec", 256, "prime256v1"])
equal([issuer.path, issuer.position, issuer.key.to_a], [leaf.path, 2, ["rsa", 3072, nil]])
raise "Mutable certificate findings" unless [report, report.certificates, leaf, leaf.path, leaf.key, leaf.expires_at].all?(&:frozen?)

view = load_view(scf)
files = view.certificate_findings
profiles = view.ssl_profile_findings
view = nil
GC.start
equal(files.certificates, [])
equal(files.unread.size, 3)
equal(files.unread[1].path, "/Common/www.crt")
raise "Missing unread reason" if files.unread[1].reason.empty?

equal(profiles.map(&:path), %w[/Shop/legacy /Shop/pqc /Shop/pqc-without-tls13 /Shop/unknown /Shop/to-origin])
equal(profiles.map { |profile| [profile.side, profile.cipher_kind, profile.ciphers, profile.post_quantum_groups] }, [
  [:clientside, :suites, "ECDHE:!RC4", []],
  [:clientside, :group, "/Common/pqc", ["X25519MLKEM768"]],
  [:clientside, :group, "/Common/pqc", []],
  [:clientside, nil, nil, nil],
  [:serverside, :group, "/Common/f5-default", []]
])
raise "Mutable SSL profile findings" unless [profiles, profiles[1], profiles[1].post_quantum_groups,
                                            profiles[1].post_quantum_groups.first].all?(&:frozen?)
puts "Ruby #{RUBY_VERSION}: TLS findings verified"
