# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"
require_relative "../lib/bigip"

client = BigIP::Client.new
ARGV.each do |path|
  request = JSON.parse(File.read(path, encoding: "UTF-8"))
  begin
    result = client.invoke(request.fetch("operation"), request.fetch("input"))
    puts JSON.generate(version: 1, result: result)
  rescue BigIP::BindingError => error
    puts JSON.generate(version: 1, error: error.record || { code: error.code, message: error.message })
  end
end
