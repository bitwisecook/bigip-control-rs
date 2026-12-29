# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "bigip"
require "digest"
require "stringio"

def check(condition)
  raise "raw RRD assertion failed" unless condition
end

def refused(code)
  yield
  raise "expected #{code}"
rescue BigIP::Error => error
  raise error unless error.code == code
  error
end

class SnapshotFixture
  ORIGIN = {authority: "east", member: "mémber", version: "21.1.0", build: "0.0.4", boot_id: "boot-a"}.freeze
  BYTES = "RRD\0".b + "0003\0fixture\xff".b

  attr_accessor :last, :body, :metadata, :on_read
  attr_reader :origins, :opens, :closes, :reads, :receipts

  def initialize
    @last = ORIGIN
    @body = BYTES
    @metadata = {origin: ORIGIN, dataset: :cpu, consistency: :coordinated_read,
                 length: BYTES.bytesize, sha256: Digest::SHA256.hexdigest(BYTES)}
    @origins = @opens = @closes = @receipts = 0
    @reads = []
  end

  def origin
    @origins += 1
    @origins == 1 ? ORIGIN : @last
  end

  def open(expected, dataset, max_bytes)
    check(expected == ORIGIN && dataset == :cpu && max_bytes == BYTES.bytesize)
    @opens += 1
    @stream = StringIO.new(@body)
    self
  end

  def read(limit)
    @reads << limit
    @on_read&.call
    @stream.read([limit, 7].min)
  end

  def close
    @closes += 1
    @stream.close
  end

  def receipt
    @receipts += 1
    @metadata
  end
end

exchange = BigIP::Exchange.new { |_request| raise "raw RRD used the REST driver" }
driver = BigIP::RestDriver.new(BigIP::Connection.exchange(exchange))
adaptor = BigIP::Adaptor.open({"east" => driver})
device = adaptor.device("east")
origin = SnapshotFixture::ORIGIN
bytes = SnapshotFixture::BYTES
read = ->(provider, target: origin, **options) {
  device.rrd_archive(target, dataset: :cpu, max_bytes: bytes.bytesize, provider: provider, **options)
}

good = SnapshotFixture.new
archive = read.call(good)
check(archive.bytes == bytes && archive.bytes.encoding == Encoding::BINARY && archive.bytes.frozen?)
check(archive.receipt == good.metadata && archive.receipt.frozen? && archive.receipt.fetch(:origin).frozen?)
check([good.origins, good.opens, good.receipts, good.closes, good.reads.last] == [2, 1, 1, 1, 1])

wrong = SnapshotFixture.new
refused("bigip.device.identity-changed") { read.call(wrong, target: origin.merge(authority: "west")) }
check(wrong.origins == 0 && wrong.opens == 0)

late = SnapshotFixture.new
late.last = origin.merge(boot_id: "boot-b")
refused("bigip.device.identity-changed") { read.call(late) }
check(late.origins == 2 && late.closes == 1)

oversize = SnapshotFixture.new
oversize.body = bytes + "\0"
refused("bigip.rrd.archive-size") { read.call(oversize) }
check(oversize.closes == 1 && oversize.receipts == 0 && oversize.reads.last == bytes.bytesize % 7 + 1)

forged = SnapshotFixture.new
forged.metadata[:sha256] = "0" * 64
refused("bigip.rrd.archive-receipt") { read.call(forged) }
check(forged.closes == 1)

broken = SnapshotFixture.new
cause = IOError.new("private provider details")
broken.on_read = -> { raise cause }
error = refused("bigip.rrd.archive-provider") { read.call(broken) }
check(error.cause.equal?(cause) && !error.message.include?(cause.message))
check(broken.closes == 1 && broken.receipts == 0)

slow = SnapshotFixture.new
slow.on_read = -> { sleep 0.06 }
begin
  read.call(slow, timeout: 0.02)
  raise "timed out copy returned an archive"
rescue BigIP::WaitTimeoutError
  check(slow.opens == 1 && slow.closes == 1 && slow.receipts == 0)
end

read = device = adaptor = nil
GC.start
check(archive.bytes == bytes)
puts "Ruby raw RRD: ok"
