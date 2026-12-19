# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "native"

module BigIP
  # Where an adaptor reaches one device. Give a Hash from each authority to a Profile to
  # Adaptor.open.
  class Profile
    # :rest, :fixture, :tmsh, :archive or :ordered.
    attr_reader :kind

    # iControl REST through a driver of the program: a CustomRestDriver, an object with the
    # method +call+, or the block. It gets a RestRequest and returns [status, headers, body].
    # Give +verifies_tls: true+ only if the driver verifies the certificate of the device: only
    # such a driver gets a secret. A FixtureDevice gives Profile.fixture.
    def self.rest(driver = nil, verifies_tls: nil, &block)
      if driver.is_a?(FixtureDevice)
        raise ArgumentError, "a fixture has no verifies_tls" unless verifies_tls.nil? && block.nil?

        return fixture(driver)
      end
      if driver.is_a?(CustomRestDriver)
        raise ArgumentError, "give a CustomRestDriver or a block, not both" if block

        sender, verifies = driver.profile_sender
        return new(:rest, sender, verifies_tls.nil? ? verifies : verifies_tls)
      end
      target = AdaptorNative.callable(driver, block, "a driver")
      raise TypeError, "a driver has the method call" unless target.respond_to?(:call)

      new(:rest, target, verifies_tls ? true : false)
    end

    # The fixture device in memory, for tests.
    def self.fixture(device)
      raise TypeError, "expected a BigIP::FixtureDevice, not #{device.class}" unless device.is_a?(FixtureDevice)

      new(:fixture, device, nil)
    end

    # tmsh of the fixture device in memory, for tests.
    def self.tmsh(device)
      raise TypeError, "expected a BigIP::FixtureDevice, not #{device.class}" unless device.is_a?(FixtureDevice)

      new(:tmsh, device, nil)
    end

    # One device through more than one driver, in this order, such as
    # Profile.ordered([Profile.rest(driver), Profile.tmsh(fixture)]). A read uses the next driver
    # only when the one before it did not send. A write goes through the first driver that carries
    # the whole change. When no driver carries it, it runs as ordered groups, which need
    # Transaction#accept_ordered. An ordered profile holds only REST and tmsh profiles: Adaptor.open
    # refuses another with InvalidError, code bigip.profile.drivers.
    def self.ordered(parts)
      raise TypeError, "the parts are an Array of BigIP::Profile" unless parts.is_a?(Array)

      parts.each do |part|
        raise TypeError, "expected a BigIP::Profile, not #{part.class}" unless part.is_a?(Profile)
      end
      new(:ordered, parts.dup.freeze, nil)
    end

    # A saved archive (UCS or SCF), from its bytes. It is read-only.
    def self.archive(name, content)
      raise TypeError, "the name is a String" unless name.is_a?(String)
      raise TypeError, "the content is a String of bytes" unless content.is_a?(String)

      new(:archive, name.dup.freeze, content.b.freeze)
    end

    def initialize(kind, target, extra)
      @kind = kind
      @target = target
      @extra = extra
      freeze
    end
    private_class_method :new

    def to_native(authority) # :nodoc:
      return [authority, kind, @target, @extra] unless kind == :ordered

      [authority, kind, @target.map { |part| part.ordered_part(authority) }, nil]
    end

    def ordered_part(authority) # :nodoc:
      if kind == :archive
        raise ErrorRecord.build({ "class" => "invalid", "code" => "bigip.profile.drivers",
                                  "message" => "an ordered profile of #{authority} holds only REST and tmsh profiles" },
                                nil)
      end
      to_native(nil)
    end
    protected :ordered_part

    # Omits the driver.
    def inspect
      "#<#{self.class} #{kind}>"
    end
  end
end
