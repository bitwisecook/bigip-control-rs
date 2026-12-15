# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

Gem::Specification.new do |spec|
  spec.name = "bigip-control"
  spec.version = ENV.fetch("BIGIP_CONTROL_VERSION")
  spec.authors = ["BIG-IP contributors"]
  spec.email = ["noreply@users.noreply.github.com"]
  spec.summary = "Ruby bindings for read-only BIG-IP management and offline planning"
  spec.description = "Invokes the separately installed bigip-control-bridge executable."
  spec.homepage = "https://github.com/bitwisecook/bigip-control-rs"
  spec.license = "MIT"
  spec.required_ruby_version = ">= 2.7"
  spec.files = Dir["lib/**/*.rb", "examples/sample_connections.rb"] + ["README.rdoc", "LICENSE"]
  spec.metadata = { "source_code_uri" => spec.homepage }
end
