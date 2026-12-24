# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"
require_relative "native"

module BigIP
  # One change of a Preview.
  class Change
    # The +key+ is the Key of the object or the part.
    attr_reader :key, :path, :classification, :before, :operation, :value

    def initialize(key, path, classification, before, operation, value)
      @key = key
      @path = path
      @classification = classification
      @before = before
      @operation = operation
      @value = value
      freeze
    end
    private_class_method :new

    def to_h
      { kind: key.kind, name: key.name, path: path, classification: classification, before: before,
        operation: operation, value: value }
    end

    def inspect
      "#<#{self.class} #{key.name} #{path.join('.')} #{classification}>"
    end
  end

  # A step of a plan that has no inverse. Preview#irreversible gives it.
  class IrreversibleStep
    # Such as "bigip.preview.irreversible".
    attr_reader :code
    # The object of the step.
    attr_reader :target
    # Why no step can undo it.
    attr_reader :reason

    def initialize(code, target, reason)
      @code = code
      @target = target
      @reason = reason
      freeze
    end
    private_class_method :new

    def self.from_h(fields) # :nodoc:
      new(fields.fetch("code"), fields["target"], fields.fetch("reason"))
    end

    def ==(other)
      other.is_a?(IrreversibleStep) && to_h == other.to_h
    end
    alias eql? ==

    def hash
      [IrreversibleStep, code, target, reason].hash
    end

    def to_h
      { code: code, target: target, reason: reason }
    end

    def inspect
      "#<#{self.class} #{code} #{target}>"
    end
  end

  # An owner that traffic uses and that changes in place, before the switch. Preview#in_place
  # gives it.
  class InPlaceOwner
    # The owner, such as an access profile.
    attr_reader :target
    # What the change does to traffic.
    attr_reader :reason

    def initialize(target, reason)
      @target = target
      @reason = reason
      freeze
    end
    private_class_method :new

    def self.from_h(fields) # :nodoc:
      new(fields["target"], fields.fetch("reason"))
    end

    def ==(other)
      other.is_a?(InPlaceOwner) && to_h == other.to_h
    end
    alias eql? ==

    def hash
      [InPlaceOwner, target, reason].hash
    end

    def to_h
      { target: target, reason: reason }
    end

    def inspect
      "#<#{self.class} #{target}>"
    end
  end

  # What a plan cannot check and the program should. Preview#warnings gives it.
  class PreviewWarning
    # The stable code.
    attr_reader :code
    # The object of the warning.
    attr_reader :target
    # What to check.
    attr_reader :reason

    def initialize(code, target, reason)
      @code = code
      @target = target
      @reason = reason
      freeze
    end
    private_class_method :new

    def self.from_h(fields) # :nodoc:
      new(fields.fetch("code"), fields["target"], fields.fetch("reason"))
    end

    def ==(other)
      other.is_a?(PreviewWarning) && to_h == other.to_h
    end
    alias eql? ==

    def hash
      [PreviewWarning, code, target, reason].hash
    end

    def to_h
      { code: code, target: target, reason: reason }
    end

    def inspect
      "#<#{self.class} #{code} #{target}>"
    end
  end

  # A group of an ordered plan: one driver and the objects that it changes in its own native
  # transaction. Preview#groups gives it.
  class OrderedGroup
    # The driver, such as "rest" or "tmsh".
    attr_reader :driver
    # The objects of the group, in order, such as "ltm pool /Common/checkout".
    attr_reader :keys

    def initialize(driver, keys)
      @driver = driver
      @keys = keys
      freeze
    end
    private_class_method :new

    def self.from_h(fields) # :nodoc:
      new(fields.fetch("driver"), fields.fetch("keys", []))
    end

    def ==(other)
      other.is_a?(OrderedGroup) && to_h == other.to_h
    end
    alias eql? ==

    def hash
      [OrderedGroup, driver, keys].hash
    end

    def to_h
      { driver: driver, keys: keys }
    end

    def inspect
      "#<#{self.class} #{driver} #{keys.join(', ')}>"
    end
  end

  # A preview: the changes, the units and the blockers. It never changes.
  class Preview
    # The digest that a stored preview and an approval name.
    attr_reader :digest
    # Each Change.
    attr_reader :changes
    # Each blocker, as an error of the taxonomy.
    attr_reader :blockers
    # Each IrreversibleStep. A commit refuses them until Transaction#accept_irreversible.
    attr_reader :irreversible
    # Each InPlaceOwner, after Transaction#activation with "in-place".
    attr_reader :in_place
    # Each PreviewWarning. A warning blocks nothing.
    attr_reader :warnings
    # Each OrderedGroup, in order. Empty when one driver carries the whole change as one switch. A
    # commit refuses groups until Transaction#accept_ordered.
    attr_reader :groups

    def initialize(digest, ready, changes, blockers, json)
      @digest = digest
      @ready = ready
      @changes = changes
      @blockers = blockers
      @document = AdaptorNative.deep_freeze(JSON.parse(json.to_s))
      @irreversible = @document.fetch("irreversible", []).map { |step| IrreversibleStep.from_h(step) }.freeze
      @in_place = @document.fetch("in_place", []).map { |owner| InPlaceOwner.from_h(owner) }.freeze
      @warnings = @document.fetch("warnings", []).map { |warning| PreviewWarning.from_h(warning) }.freeze
      @groups = @document.fetch("groups", []).map { |group| OrderedGroup.from_h(group) }.freeze
      freeze
    end
    private_class_method :new

    # True when nothing blocks the change.
    def ready?
      @ready
    end

    # The code of each blocker.
    def blocker_codes
      blockers.map(&:code)
    end

    def units
      @document.fetch("units", [])
    end

    # The objects that Transaction#load must read before the change is ready, such as
    # <tt>ltm pool /P/web</tt>.
    def requirements
      @document.fetch("requirements", [])
    end

    # The whole preview as a frozen Hash.
    def to_h
      @document
    end

    def inspect
      "#<#{self.class} #{digest} ready=#{ready?} changes=#{changes.size}>"
    end
  end
end
