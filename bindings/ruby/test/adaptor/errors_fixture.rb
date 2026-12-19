# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Reads the shared error fixtures from bindings/tests/test_errors.py, one case a line: the name, a
# tab and the record. The native module makes the error of each record through
# bigip_error_from_record, and errors.rb makes the error of Ruby. This prints what the binding
# gives for each case, as one JSON line, for the checker to compare with the table.

require "json"
require "timeout"
require "bigip"

TABLE = JSON.parse(File.read(File.expand_path("../../../tests/errors.json", __dir__)))
CASES = TABLE["cases"].map { |item| [item["name"], item] }.to_h

# The built-in class of a name, such as "KeyError" or "Timeout::Error".
def builtin(name)
  name.split("::").reduce(Object) { |scope, part| scope.const_get(part) }
end

$stdin.each_line do |line|
  next if line.strip.empty?

  name, record = line.chomp.split("\t", 2)
  error = BigIP::AdaptorNative.error_from_record(record)
  raise "#{name}: the library did not read the record" if error.nil?
  raise "#{name}: the error is not a BigIP::Error" unless error.is_a?(BigIP::Error) && error.is_a?(StandardError)

  expected = CASES.fetch(name)
  cause = error.cause
  raise "#{name}: the cause is not a BigIP::Error" unless cause.nil? || cause.is_a?(BigIP::Error)
  if error.is_a?(BigIP::PartialError)
    failed = error.outcomes.map(&:last).compact
    raise "#{name}: items is not the failed outcomes" unless failed == error.items && !failed.empty?
    raise "#{name}: an item is not a BigIP::Error" unless failed.all? { |item| item.is_a?(BigIP::Error) }
  end
  puts JSON.generate(
    "name" => name,
    "type" => error.class.name.split("::").last,
    "code" => error.code,
    "class" => error.error_class,
    "retry" => error.retry_advice,
    "retry_after" => error.retry_after,
    "delivery" => error.delivery,
    "retryable" => error.retryable?,
    "in_doubt" => error.is_a?(BigIP::InDoubtError),
    "device" => error.device,
    "source" => error.source,
    "operation" => error.operation,
    "attempts" => error.attempts.length,
    "cause" => cause&.code,
    "builtin" => Array(expected["builtin"]["ruby"]).select { |type| error.is_a?(builtin(type)) },
    "never" => Array(expected["never"]["ruby"]).select { |type| error.is_a?(builtin(type)) }
  )
end
