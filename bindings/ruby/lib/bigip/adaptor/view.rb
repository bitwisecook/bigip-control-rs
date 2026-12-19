# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
  # One field of an Observation.
  class Field
    # The catalogue name.
    attr_reader :name
    # :known, :null, :unset, :unread or :opaque.
    attr_reader :state
    # The value of a known field, or the text of an opaque one. Else nil. A list is a frozen
    # Array.
    attr_reader :value
    # :text, :integer, :flag, :address, :endpoint or :list, or nil.
    attr_reader :type

    def initialize(name, state, value, type)
      @name = name
      @state = state
      @value = value
      @type = type
      freeze
    end
    private_class_method :new

    def known?
      state == :known
    end

    def ==(other)
      other.is_a?(Field) && to_a == other.to_a
    end
    alias eql? ==

    def hash
      to_a.hash
    end

    def to_a
      [name, state, value, type]
    end

    def inspect
      "#<#{self.class} #{name} #{state} #{value.inspect}>"
    end
  end

  # The facts about one object from one source.
  class Observation
    # The Key.
    attr_reader :key
    # The source of the facts, such as "rest" or "archive".
    attr_reader :source
    # :present, :absent if a read proved that the object does not exist, or :unknown.
    attr_reader :presence
    # The revision of the object, or nil.
    attr_reader :revision
    # A frozen Hash from each catalogue name to its Field, in name order.
    attr_reader :fields
    # A frozen Hash from the name of each part, such as a pool member, to its Observation.
    attr_reader :parts
    # A frozen Hash from each field that another driver of the device gave, because the driver of
    # #source does not give it, to that driver.
    attr_reader :sources
    # A frozen Hash from each field that another driver gives with a different value to an Array
    # of [driver, Field]. The field keeps the value of the first driver in the order of the profile.
    attr_reader :differences

    def initialize(key, source, presence, revision, fields, parts, sources, differences)
      @key = key
      @source = source
      @presence = presence
      @revision = revision
      @fields = fields
      @parts = parts
      @sources = sources
      @differences = differences
      freeze
    end
    private_class_method :new

    # The Field of a catalogue name, or nil if the source did not give it.
    def field(name)
      fields[name.to_s]
    end
    alias [] field

    # The driver that gave a field: #source, or another driver of the device.
    def source_of(name)
      sources.fetch(name.to_s, source)
    end

    def present?
      presence == :present
    end

    def inspect
      "#<#{self.class} #{key} #{presence} source=#{source} fields=#{fields.size} parts=#{parts.size}>"
    end
  end

  # One field that two drivers of a device give with different values. The view keeps the value
  # of the first driver in the order of the profile. View#differences gives it.
  class SourceDifference
    # The Key of the object or the part.
    attr_reader :key
    # The catalogue name of the field.
    attr_reader :field
    # The Field that the view keeps, or nil.
    attr_reader :kept
    # The driver of the kept value.
    attr_reader :source
    # A frozen Array of [driver, Field] for each other driver.
    attr_reader :others

    def initialize(key, field, kept, source, others)
      @key = key
      @field = field
      @kept = kept
      @source = source
      @others = others
      freeze
    end
    private_class_method :new

    # One SourceDifference for each field of each key, from the entries of the native module.
    def self.from_entries(entries) # :nodoc:
      entries.chunk_while { |one, other| one[0] == other[0] && one[1] == other[1] }.map do |group|
        key, field, source, kept = group.first
        new(key, field, kept, source, group.map { |entry| [entry[4], entry[5]].freeze }.freeze)
      end.freeze
    end

    def inspect
      "#<#{self.class} #{key} #{field} source=#{source} others=#{others.map(&:first).join(',')}>"
    end
  end

  # A loaded view. It never changes, and access does no I/O. It is Enumerable over each
  # Observation, in key order.
  class View
    include Enumerable

    attr_reader :authority
    # Each SourceDifference: each field that two drivers of the device give with different values,
    # in key order, the parts after their object.
    attr_reader :differences

    def initialize(authority, observations, differences, handle = nil)
      @authority = authority
      @observations = observations
      @index = observations.map { |observation| [observation.key, observation] }.to_h.freeze
      @differences = SourceDifference.from_entries(differences)
      @handle = handle
      freeze
    end
    private_class_method :new

    # The native view, for Device#adopt. Raises ArgumentError for a view that is not from a load.
    def native_handle # :nodoc:
      @handle or raise ArgumentError, "the view is not from a load"
    end

    def each(&block)
      return enum_for(:each) { size } unless block

      @observations.each(&block)
      self
    end

    def size
      @observations.size
    end
    alias length size

    # Each Key, in order.
    def keys
      @index.keys
    end

    # The Observation of a key, or nil if the view does not have it.
    def get(key)
      @index[key]
    end
    alias [] get

    # The Observation of a key. Raises KeyError if the view does not have it.
    def fetch(key)
      @index.fetch(key)
    end

    def key?(key)
      @index.key?(key)
    end

    def inspect
      "#<#{self.class} #{authority} size=#{size}>"
    end
  end
end
