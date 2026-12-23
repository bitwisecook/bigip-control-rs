# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Fails one exchange of the program in each way, for bindings/tests/test_error_matrix.py.

require "bigip"

POOL = "/P/checkout"
WEB1 = "/P/web1:8443"
FAULTS = {
  "rest-transaction" => ["PATCH", "/mgmt/tm/transaction/"],
  "rest-read" => ["GET", "/mgmt/tm/ltm/pool"]
}.freeze

def shown(error)
  kind = error.is_a?(BigIP::InDoubtError) ? "in-doubt" : "error"
  [kind, error.error_class, error.code, error.delivery, error.retry_advice, error.retryable?].join(",")
end

def result
  yield
rescue BigIP::Error => error
  shown(error)
end

def ended(outcome)
  outcome.committed? ? "committed" : "unchanged"
end

def write(adaptor, lab)
  device = adaptor.device("east-a")
  tx = device.transaction
  tx.set(device.key("ltm/pool", POOL), ["members", WEB1, "ratio"], 5)
  tx.load
  out = { "result" => result { ended(tx.commit) } }
  out["applied"] = lab.ratio(POOL, WEB1) == 5
  out["state"] = tx.run.status.state
  if out["state"].to_s == "in-doubt"
    adaptor.recover
    run = adaptor.run(tx.run.id)
    out["recovered"] = result { ended(run.outcome) }
    out["recovered_state"] = run.status.state
  end
  out
end

def read(adaptor)
  device = adaptor.device("east-a")
  pool = device.key("ltm/pool", POOL)
  { "result" => result { device.load(keys: [pool]).fetch(pool).presence } }
end

$stdin.each_line(chomp: true) do |line|
  name, action, status, body = line.split("\t", -1)
  route = name.split("/").first
  method, path = FAULTS.fetch(route)
  lab = BigIP::FixtureDevice.with_pool(POOL, [[WEB1, 2]])
  sends = 0
  exchange = BigIP::Exchange.new do |request|
    next lab.answer(request) unless request.method == method && request.target.include?(path)

    sends += 1
    lab.answer(request) if action == "apply"
    raise IOError, "no reply" if status == "0"

    [Integer(status), { "Content-Type" => "application/json" }, body]
  end
  driver = BigIP::RestDriver.new(BigIP::Connection.exchange(exchange))
  adaptor = BigIP::Adaptor.open({ "east-a" => driver })
  fields = route == "rest-read" ? read(adaptor) : write(adaptor, lab)
  fields["sends"] = sends
  puts [name, *fields.map { |field, value| "#{field}=#{value}" }].join("\t")
end
