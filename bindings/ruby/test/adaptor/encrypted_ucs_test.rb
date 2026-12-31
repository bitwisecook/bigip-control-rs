# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "bigip"
require "digest"
require "stringio"
require "timeout"

module UCSFixture
  PAYLOAD = "\x8cverified archive body tail".b.freeze
  MEMBER = "machineId:edge".freeze
  VERSION = "21.1.0.4".freeze
  BUILD = "0.0.3".freeze
  DIGEST = Digest::SHA256.hexdigest(PAYLOAD).freeze

  class Device
    attr_reader :parts

    def initialize(changed: false)
      @parts = 0
      @changed = changed
    end

    def with_adaptor
      exchange = BigIP::Connection.exchange(verifies_tls: true) { |request| send_request(request) }
      yield BigIP::Adaptor.open({"edge" => BigIP::RestDriver.new(exchange.with_account("ucs-reader"))})
    end

    def send_request(request)
      raise "expected a read" unless request.method == "GET"
      case request.target
      when "/mgmt/tm/auth/user/ucs-reader"
        [200, {}, '{"partitionAccess":[{"name":"all-partitions","role":"admin"}]}']
      when "/mgmt/tm/sys/version"
        [200, {}, '{"entries":{"version":{"nestedStats":{"entries":{"Version":{"description":"21.1.0.4"},"Build":{"description":"0.0.3"}}}}}}']
      when "/mgmt/tm/cm/device"
        [200, {}, '{"items":[{"selfDevice":true,"machineId":"edge"}]}']
      when "/mgmt/shared/file-transfer/ucs-downloads/reviewed.ucs"
        @parts += 1
        range = request.headers.to_h.transform_keys(&:downcase).fetch("content-range")
        if @parts == 1
          raise "wrong initial range" unless range == "0-26/0"
          [200, {"Content-Range" => "0-21/27"}, PAYLOAD.byteslice(0, 22)]
        else
          raise "wrong second range" unless @parts == 2 && range == "22-26/0"
          [200, {"Content-Range" => "22-26/27"}, @changed ? " fail" : PAYLOAD.byteslice(22, 5)]
        end
      else
        raise "unexpected request #{request.target}"
      end
    end
  end

  class Staging < StringIO
    attr_reader :flushes

    def initialize(on_write: nil)
      super("".b)
      @flushes = 0
      @caller = Thread.current
      @on_write = on_write
    end

    def write(part)
      raise "writer ran on the wrong thread" unless Thread.current == @caller
      raise "writer did not get binary bytes" unless part.encoding == Encoding::BINARY
      return @on_write.call(part) if @on_write
      super
    end

    def flush
      raise "flush ran on the wrong thread" unless Thread.current == @caller
      @flushes += 1
      super
    end
  end

  def self.request
    BigIP::EncryptedUCSRequest.new(member: MEMBER, version: VERSION, build: BUILD, name: "reviewed.ucs",
                                   size: PAYLOAD.bytesize, sha256: DIGEST)
  end
end

fixture = UCSFixture::Device.new
fixture.with_adaptor do |adaptor|
  staging = UCSFixture::Staging.new
  receipt = adaptor.device("edge").download_encrypted_ucs(UCSFixture.request, staging, max_bytes: 27, timeout: 5)
  unless receipt.is_a?(BigIP::EncryptedUCSReceipt) && receipt.frozen? &&
      [receipt.member, receipt.version, receipt.build, receipt.size, receipt.sha256] ==
        [UCSFixture::MEMBER, UCSFixture::VERSION, UCSFixture::BUILD, 27, UCSFixture::DIGEST]
    raise "wrong verified receipt"
  end
  raise "wrong verified bytes" unless staging.string == UCSFixture::PAYLOAD && staging.flushes == 1 && fixture.parts == 2
end

fixture = UCSFixture::Device.new(changed: true)
fixture.with_adaptor do |adaptor|
  staging = UCSFixture::Staging.new
  begin
    adaptor.device("edge").download_encrypted_ucs(UCSFixture.request, staging, max_bytes: 27)
    raise "changed digest produced a receipt"
  rescue BigIP::Error => error
    raise unless error.code == "bigip.file.digest"
  end
  raise "flushed an unverified archive" unless staging.flushes == 0 && fixture.parts == 2
end

fixture = UCSFixture::Device.new
fixture.with_adaptor do |adaptor|
  refused = IOError.new("staging refused")
  staging = UCSFixture::Staging.new(on_write: ->(_part) { raise refused })
  begin
    adaptor.device("edge").download_encrypted_ucs(UCSFixture.request, staging, max_bytes: 27)
    raise "writer refusal produced a receipt"
  rescue IOError => error
    raise unless error.equal?(refused)
  end
  raise "continued after writer refusal" unless staging.flushes == 0 && fixture.parts == 1
end

fixture = UCSFixture::Device.new
fixture.with_adaptor do |adaptor|
  staging = UCSFixture::Staging.new(on_write: ->(_part) { throw :refuse_ucs, :stopped })
  outcome = catch(:refuse_ucs) { adaptor.device("edge").download_encrypted_ucs(UCSFixture.request, staging, max_bytes: 27) }
  raise "writer throw was lost" unless outcome == :stopped && staging.flushes == 0 && fixture.parts == 1
end

fixture = UCSFixture::Device.new
fixture.with_adaptor do |adaptor|
  device = adaptor.device("edge")
  started = Queue.new
  release = Queue.new
  interrupted = Class.new(StandardError)
  writer = Thread.new do
    staging = UCSFixture::Staging.new(on_write: lambda do |part|
      started << true
      release.pop
      part.bytesize
    end)
    begin
      device.download_encrypted_ucs(UCSFixture.request, staging, max_bytes: 27)
    rescue interrupted
      staging.flushes
    end
  end
  begin
    Timeout.timeout(10) { started.pop }
    writer.raise(interrupted)
    raise "continued after interrupted write" unless Timeout.timeout(10) { writer.value } == 0 && fixture.parts == 1
  ensure
    release << true
    Timeout.timeout(10) { writer.join }
  end
end

puts "Ruby encrypted UCS: verified receipt, digest mismatch, staging refusal, throw and interruption"
