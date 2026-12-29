# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

Gem::Specification.new do |spec|
  spec.name = "bigip-control"
  spec.version = ENV.fetch("BIGIP_CONTROL_VERSION")
  spec.authors = ["BIG-IP contributors"]
  spec.email = ["noreply@users.noreply.github.com"]
  spec.summary = "Ruby bindings for BIG-IP management and offline planning"
  spec.description = "Reads BIG-IP configurations, and plans and makes changes, with the native library in the " \
                     "process of your program. BigIP::Adaptor is the front door."
  spec.homepage = "https://github.com/bitwisecook/bigip-control-rs"
  spec.license = "MIT"
  spec.required_ruby_version = ">= 2.6"
  # The modules are for one processor and system. The platform omits the version of the system.
  native = Dir["lib/bigip/native/**/*.{bundle,so}"]
  unless native.empty?
    spec.platform = Gem::Platform.new([`uname -m`.strip, RUBY_PLATFORM[/darwin|linux/]])
  end
  spec.files = Dir["lib/**/*.rb", "examples/adaptor/certificate_path.rb", "examples/adaptor/cached_drivers.rb",
                   "examples/profile/sample_connections.rb", "examples/driver/declared.rb",
                   "examples/secret/secrets.rb", "examples/secret/write_secret.rb", "examples/transport/driver.rb", "examples/transport/net_http_driver.rb",
                   "examples/driver/tmsh_change.rb", "sig/**/*.rbs"] + native + ["README.rdoc", "LICENSE"]
  spec.metadata = { "source_code_uri" => spec.homepage }
end
