# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Run each request file of the binding protocol, and show the answer as JSON.
#
# The tests use this program to compare the languages. It does not connect to a device.
#
#   ruby layers.rb REQUEST.json ...

require "json"
require_relative "../lib/bigip"

ARGV.each do |path|
  request = JSON.parse(File.read(path, encoding: "UTF-8"))
  # Give the operation and its input to the library. An error is also an answer here.
  begin
    result = BigIP.invoke(request.fetch("operation"), request.fetch("input"))
    puts JSON.generate(version: 1, result: result)
  rescue BigIP::BindingError => error
    puts JSON.generate(version: 1, error: error.record || { code: error.code, message: error.message })
  end
end
