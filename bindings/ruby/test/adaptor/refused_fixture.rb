# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Run by bindings/tests/test_refused_registration.py, with the library of refusing_library.py.

require "bigip"
require "weakref"

ROUNDS = 50

class Silent < BigIP::Exchange
  def call(_request)
    [500, {}, ""]
  end
end

class Nothing
  def call(*)
    nil
  end
end

def open_refused
  exchange, resolver, credentials = objects = [Silent.new, Nothing.new, Nothing.new]
  begin
    driver = BigIP::RestDriver.new(BigIP::Connection.exchange(exchange))
    providers = BigIP::Providers.in_memory(secrets: resolver, credentials: credentials)
    BigIP::Adaptor.open({ "east-a" => driver }, providers: providers)
  rescue ArgumentError
    return objects.map { |object| WeakRef.new(object) }
  end
  raise "the library did not refuse the registration"
end

objects = Array.new(ROUNDS) { open_refused }.transpose
GC.start
# The GC looks for references on the stack too, so it can keep the objects of a few rounds.
objects.zip(%w[exchange resolver credentials]) do |refs, name|
  held = refs.count(&:weakref_alive?)
  raise "something still holds #{held} of #{ROUNDS} objects: #{name}" if held > ROUNDS / 10
end
puts "released"
