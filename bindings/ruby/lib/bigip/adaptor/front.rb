# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"
require_relative "../error"
require_relative "../secret/secrets"
require_relative "../transport/custom_rest"
require_relative "errors"

module BigIP
  # The front door, in the native module of the gem:
  #
  #   adaptor = BigIP::Adaptor.open({ "east-a" => BigIP::Profile.rest(driver) })
  #   device = adaptor.device("east-a")
  #   pool = device.key("ltm/pool", "/Common/checkout")
  #   view = device.load(keys: [pool])
  #   tx = device.transaction(request_id: "change-1")
  #   tx.set(pool, ["members", "/Common/web1:80", "ratio"], 5)
  #   outcome = tx.commit(timeout: 30)
  #
  # A wait takes +timeout:+ in seconds, which is the limit of its call. The limit ends the wait and
  # raises WaitTimeoutError, and never ends the run: tx.run then gives the run, and run.outcome
  # waits again. Each wait releases the GVL, so other Ruby threads run. Thread#raise,
  # Thread#kill, Timeout.timeout and Ctrl-C end a wait promptly with their own exception, and the
  # run continues in the same way. A driver and a resolver always run in the Ruby thread
  # "bigip-callbacks" of the binding.
  module Front # :nodoc:
    MAXIMUM_MS = 0xFFFF_FFFF
    @loaded = false

    # Loads the native module. Raises LoadError if the gem has none for this Ruby.
    def self.load_native
      return if @loaded

      DriverClient.load_native
      Native.init_front
      @loaded = true
    end

    # Seconds to the milliseconds of the limit of a call, rounded up. nil has no limit.
    def self.milliseconds(timeout)
      return nil if timeout.nil?
      unless timeout.is_a?(Numeric) && timeout.real? && timeout.to_f.finite?
        raise TypeError, "timeout is a number of seconds"
      end
      raise ArgumentError, "timeout must be more than 0 seconds" unless timeout.positive?

      milliseconds = (timeout * 1000).ceil
      raise ArgumentError, "timeout is too long" if milliseconds > MAXIMUM_MS

      milliseconds
    end

    # The answer of a driver as [status, pairs of headers, body].
    def self.driver_answer(found)
      unless found.is_a?(Array) && found.size == 3
        raise TypeError, "a driver returns [status, headers, body], not #{found.class}"
      end

      status, headers, body = found
      pairs = headers.to_a.flat_map do |name, values|
        Array(values).map { |value| [name.to_s, value.to_s] }
      end
      [Integer(status), pairs, body.to_s]
    end

    # Asks a resolver of the program. Returns a copy of the value that the native code overwrites.
    def self.resolve_secret(resolver, location, source, version, kind, settings, application)
      lookup = SecretLookup.new(location.freeze, source: source.freeze, version: version&.freeze,
                                                 kind: kind.freeze, settings: settings.freeze,
                                                 application: application.freeze)
      found = resolver.respond_to?(:resolve) ? resolver.resolve(lookup) : resolver.call(lookup)
      case found
      when nil then nil
      when SecretValue
        revealed = found.reveal
        begin
          copy(revealed)
        ensure
          revealed.bytesize.times { |index| revealed.setbyte(index, 0) }
          found.clear
        end
      when String then copy(found)
      else raise TypeError, "a resolver returns a String, a SecretValue or nil, not #{found.class}"
      end
    end

    def self.copy(text)
      (String.new(capacity: text.bytesize) << text).force_encoding(Encoding::BINARY)
    end

    def self.error(fields, adaptor)
      ErrorRecord.value_of_fields(fields, adaptor)
    end

    # The error of one record of the library, as bigip_error_record gives it, with its cause. Nil
    # if the text is not a record.
    def self.error_from_record(json)
      load_native
      fields = native_error_fields(json.to_s)
      fields && ErrorRecord.value_of_fields(fields, nil)
    end

    # Raises the error of a call. With a cause from a driver or a resolver, that is the cause.
    # Else the error of the layer below in the record is the cause. Without either, Ruby sets the
    # cause when the call was in a rescue.
    def self.raise_error(fields, adaptor, cause)
      error = ErrorRecord.from_fields(fields, adaptor)
      cause ||= ErrorRecord.cause_of(fields, adaptor)
      raise error if cause.nil?

      raise error, cause: cause
    end

    def self.deep_freeze(value)
      case value
      when Hash then value.each_value { |item| deep_freeze(item) }
      when Array then value.each { |item| deep_freeze(item) }
      when String then value.freeze
      end
      value.freeze
    end

    def self.callable(target, block, what)
      raise ArgumentError, "give #{what} or a block, not both" if target && block

      target ||= block
      raise ArgumentError, "give #{what} or a block" if target.nil?

      target
    end
  end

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

        sender, verifies = driver.front_sender
        return new(:rest, sender, verifies_tls.nil? ? verifies : verifies_tls)
      end
      target = Front.callable(driver, block, "a driver")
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

  # The providers of an adaptor: the journal and the resolver of secrets.
  #
  # A resolver is an object with the method +resolve+, a Proc, or the block. It gets a
  # SecretLookup and returns a String, a SecretValue, or nil if it does not have the secret.
  class Providers
    # The directory of a durable journal, or nil for a journal in memory.
    attr_reader :journal

    # A journal in memory, which ends with the process.
    def self.in_memory(secrets: nil, &block)
      new(nil, resolver(secrets, block))
    end

    # A durable journal in a directory. A run continues from it in another process.
    def self.journal(directory, secrets: nil, &block)
      new(directory.to_s.dup.freeze, resolver(secrets, block))
    end

    def self.resolver(secrets, block)
      return nil if secrets.nil? && block.nil?

      target = Front.callable(secrets, block, "a resolver")
      unless target.respond_to?(:resolve) || target.respond_to?(:call)
        raise TypeError, "a resolver has the method resolve or call"
      end

      target
    end
    private_class_method :resolver

    def initialize(journal, secrets)
      @journal = journal
      @secrets = secrets
      freeze
    end
    private_class_method :new

    # The same providers with this resolver.
    def with_secrets(resolver = nil, &block)
      self.class.__send__(:new, journal, self.class.__send__(:resolver, resolver, block))
    end

    # True if a resolver gives secrets.
    def secrets?
      !@secrets.nil?
    end

    def to_native # :nodoc:
      [journal, @secrets]
    end

    # Omits the resolver.
    def inspect
      "#<#{self.class} journal=#{journal.inspect} secrets=#{secrets?}>"
    end
  end

  # An open adaptor. Adaptor.open gives it.
  class Adaptor
    # Opens an adaptor. The profiles are a Hash from each authority to a Profile. Without
    # providers, the journal is in memory. Raises LoadError if the gem has no native module for
    # this Ruby.
    def self.open(profiles, providers: nil)
      raise TypeError, "the profiles are a Hash from each authority to a BigIP::Profile" unless profiles.is_a?(Hash)
      unless providers.nil? || providers.is_a?(Providers)
        raise TypeError, "expected BigIP::Providers, not #{providers.class}"
      end

      Front.load_native
      entries = profiles.map do |authority, profile|
        raise TypeError, "expected a BigIP::Profile, not #{profile.class}" unless profile.is_a?(Profile)

        profile.to_native(authority.to_s)
      end
      native_open(entries, providers&.to_native)
    end

    # The Device of an authority. No I/O.
    def device(authority)
      native_device(authority.to_s)
    end

    # Finds a Run by its ID, from this or another process.
    def run(id)
      native_run(id.to_s)
    end

    # Continues each run of the journal that has no final outcome. Returns each RunStatus.
    def recover
      native_recover
    end

    def inspect
      "#<#{self.class}>"
    end
  end

  # One device of an adaptor. Adaptor#device gives it.
  class Device
    attr_reader :authority

    # The Key of an object of a catalogue kind, such as "ltm/pool". No I/O. Raises InvalidError
    # for a kind that the catalogue does not have.
    def key(kind, path)
      native_key(kind, path)
    end

    # Loads objects into a View: every object of the kind, or the keys, or both, and each object
    # that a link path of +follow+ reaches. With +whole+, the account sees every partition, so a
    # missing object is absent.
    def load(kind: nil, keys: [], follow: [], whole: false, timeout: nil)
      authority, observations, differences, handle = native_load(kind, Array(keys), Array(follow),
                                                                 whole ? true : false, Front.milliseconds(timeout))
      View.__send__(:new, authority, observations, differences, handle)
    end

    # A Transaction on this device. No I/O. The request ID finds the same run again. With an
    # +owner+, it changes objects for that owner: a claim of another owner is a blocker. Without
    # one, it changes only unclaimed objects.
    def transaction(request_id: nil, owner: nil)
      tx = native_transaction(request_id&.to_s)
      tx.__send__(:native_set_owner, owner.to_s) unless owner.nil?
      tx
    end

    # Records ownership claims of existing objects, with no change to their fields: the live
    # revision, the +managed+ fields (none is the full object), the +actor+ and the +approval+.
    # With +expected+, a View of the review, each object must be as that view read it. All claims
    # are written, or none. Returns a Claim for each key.
    #
    # Raises NotFoundError (bigip.adopt.absent) for an object that is not present, StaleError
    # (bigip.adopt.changed) for an object that changed since +expected+, and ConflictError
    # (bigip.ownership.other) for an object of another owner.
    def adopt(keys, owner:, actor:, approval:, managed: [], expected: nil, timeout: nil)
      unless expected.nil? || expected.is_a?(View)
        raise TypeError, "expected a BigIP::View, not #{expected.class}"
      end

      native_adopt(Array(keys), owner, Array(managed), actor, approval, expected&.native_handle,
                   Front.milliseconds(timeout))
    end

    # The Claim of each key, or nil. Reads the journal only.
    def claims(keys)
      native_claims(Array(keys))
    end

    # Ends the management of objects by their owner, and leaves the objects in place. Returns the
    # Claim that ended for each key. Raises NotFoundError (bigip.ownership.none) for an object
    # with no claim. Reads and writes the journal only.
    def relinquish(keys, owner:, actor:, approval:)
      native_relinquish(Array(keys), owner, actor, approval)
    end

    # A Transaction from the stored form of a preview: a Hash, or its JSON text. Qualify reads
    # again.
    def restore(stored)
      native_restore(stored.is_a?(String) ? stored : JSON.generate(stored))
    end

    def inspect
      "#<#{self.class} #{authority}>"
    end
  end

  # The key of an object: its catalogue kind and its full name. Two keys with the same kind and
  # name are equal.
  class Key
    attr_reader :kind, :name

    def ==(other)
      other.is_a?(Key) && kind == other.kind && name == other.name
    end
    alias eql? ==

    def hash
      [Key, kind, name].hash
    end

    def to_s
      "#{kind} #{name}"
    end

    def inspect
      "#<#{self.class} #{kind} #{name}>"
    end
  end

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

  # An ownership claim of one object, in the journal of the adaptor. Device#adopt, Device#claims
  # and Device#relinquish give it. Two claims with the same values are equal.
  class Claim
    # The authority of the device.
    attr_reader :authority
    # The Key of the object.
    attr_reader :key
    # The owner, such as an application.
    attr_reader :owner
    # A frozen Array of the fields that the owner manages. Empty for the full object.
    attr_reader :managed
    # The revision of the object at the adoption, or nil.
    attr_reader :revision
    # The digest of the object at the adoption.
    attr_reader :digest
    # Who adopted it.
    attr_reader :actor
    # The approval of the adoption, such as a change ticket.
    attr_reader :approval
    # Seconds since 1970 of the adoption.
    attr_reader :at

    def initialize(authority, key, owner, managed, revision, digest, actor, approval, at)
      @authority = authority
      @key = key
      @owner = owner
      @managed = managed
      @revision = revision
      @digest = digest
      @actor = actor
      @approval = approval
      @at = at
      freeze
    end
    private_class_method :new

    def to_a
      [authority, key, owner, managed, revision, digest, actor, approval, at]
    end

    def ==(other)
      other.is_a?(Claim) && to_a == other.to_a
    end
    alias eql? ==

    def hash
      to_a.hash
    end

    def inspect
      "#<#{self.class} #{key} owner=#{owner}>"
    end
  end

  # A value that another resource gives later, for Transaction#add and Transaction#converge.
  # Qualify refuses the transaction until a later edit gives the value.
  class Pending
    attr_reader :source

    def initialize(source)
      raise TypeError, "the source is a String" unless source.is_a?(String)

      @source = source.dup.freeze
      freeze
    end

    def ==(other)
      other.is_a?(Pending) && source == other.source
    end
    alias eql? ==

    def hash
      [Pending, source].hash
    end
  end

  # One change of a Preview.
  class Change
    attr_reader :kind, :name, :path, :classification, :before, :operation, :value

    def initialize(kind, name, path, classification, before, operation, value)
      @kind = kind
      @name = name
      @path = path
      @classification = classification
      @before = before
      @operation = operation
      @value = value
      freeze
    end
    private_class_method :new

    def to_h
      { kind: kind, name: name, path: path, classification: classification, before: before,
        operation: operation, value: value }
    end

    def inspect
      "#<#{self.class} #{name} #{path.join('.')} #{classification}>"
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
    # Each OrderedGroup, in order. Empty when one driver carries the whole change as one switch. A
    # commit refuses groups until Transaction#accept_ordered.
    attr_reader :groups

    def initialize(digest, ready, changes, blockers, json)
      @digest = digest
      @ready = ready
      @changes = changes
      @blockers = blockers
      @document = Front.deep_freeze(JSON.parse(json.to_s))
      @irreversible = @document.fetch("irreversible", []).map { |step| IrreversibleStep.from_h(step) }.freeze
      @in_place = @document.fetch("in_place", []).map { |owner| InPlaceOwner.from_h(owner) }.freeze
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

  # A transaction: edits bound to a device and its journal. Device#transaction gives it. Each
  # edit does no I/O and returns the transaction. A wait takes +timeout:+ in seconds.
  class Transaction
    attr_reader :request_id

    # The Run, from admission, or nil before it.
    def run
      native_run
    end

    # Sets a field. The path names the field, such as ["members", "/Common/web1:80", "ratio"]. The
    # value is a String, an Integer, true, false or an Array of them. Clear gives a field its
    # default.
    def set(key, path, value)
      raise ArgumentError, "nil is not a value: clear gives the field its default" if value.nil?

      native_set(key, path, value)
    end

    # Gives a field back its default.
    def clear(key, path)
      native_clear(key, path)
    end

    # A value that another resource gives later.
    def pending(key, path, source)
      native_pending(key, path, source)
    end

    # Creates an object with these fields: a Hash from each catalogue name to a value or a
    # Pending.
    def add(key, fields)
      native_add(key, fields)
    end

    # Deletes an object.
    def delete(key)
      native_delete(key)
    end

    # Sets how the change of an owner that traffic uses, a WAF policy or an access profile, goes
    # into effect: "copy" or "in-place". With "in-place" the store and the apply run before the
    # switch, and Preview#in_place lists the owner. Another mode raises an InvalidError.
    def activation(key, mode)
      native_activation(key, mode)
    end

    # Makes each managed field have its desired value: a value, a Pending, or nil for a null. A
    # managed field with no desired value is cleared. Without +managed+, the transaction manages
    # exactly the fields given.
    def converge(key, desired, managed: nil)
      native_converge(key, desired, managed)
    end

    # Sets a field for a secret to a SecretToken. Only the driver gets the value, from the
    # resolver of the providers, just before the send, and only through a driver that verifies
    # the device.
    def secret(key, path, token)
      native_secret(key, path, token)
    end

    # The stored form of the preview, as a frozen Hash with no secret. Device#restore takes it.
    def stored
      Front.deep_freeze(JSON.parse(native_stored))
    end

    # Reads the baseline of each object that the edits name.
    def load(timeout: nil)
      native_load(Front.milliseconds(timeout))
    end

    # The pure Preview. It does no I/O.
    def preview
      native_preview
    end

    # Every reason why the end result of the edits is not valid, as errors. Pure.
    def check
      native_check
    end

    # Accepts the steps that have no inverse, which Preview#irreversible gives. Without this, submit
    # and commit refuse them with bigip.qualify.irreversible.
    def accept_irreversible
      native_accept_irreversible
    end

    # Accepts an ordered plan: a change that no single driver carries runs as the groups that
    # Preview#groups gives, each in its own native transaction. Without this, submit and commit
    # refuse it with bigip.plan.ordered.
    def accept_ordered
      native_accept_ordered
    end

    # Refuses each step that has no inverse, also after an accept, with bigip.call.irreversible.
    def forbid_irreversible
      native_forbid_irreversible
    end

    # Reads the footprint again and checks it. No effect. Returns the Preview.
    def qualify(timeout: nil)
      native_qualify(Front.milliseconds(timeout))
    end

    # Qualifies, admits with the request ID, and gives the Run without a wait for its outcome.
    def submit(timeout: nil)
      native_submit(Front.milliseconds(timeout))
    end

    # Submits, then waits for the Outcome.
    def commit(timeout: nil)
      native_commit(Front.milliseconds(timeout))
    end

    # Locks, runs each step before the switch, and stops before it. Returns a Prepared. The
    # Prepared renews the locks until its commit, its stop, the GC or the hold limit.
    def prepare(timeout: nil)
      native_prepare(Front.milliseconds(timeout))
    end

    # Sets how long a Prepared waits for the program before it aborts, in seconds. A part of a
    # second counts as a full second.
    def hold_limit=(seconds)
      unless seconds.is_a?(Numeric) && seconds.real? && seconds.finite? && !seconds.negative?
        raise ArgumentError, "a hold limit is a number of seconds that is not negative"
      end

      native_set_hold_limit(seconds.ceil)
    end

    def inspect
      "#<#{self.class} #{request_id}>"
    end
  end

  # A transaction that ran each step before its switch and holds its locks. Transaction#prepare
  # gives it. A commit or a stop uses it up: a second one raises ConflictError with the code
  # bigip.prepare.done. Without a commit or a stop, the locks expire and the hold limit aborts
  # the run. It is safe in threads.
  class Prepared
    # The Run.
    def run
      native_run
    end

    # The qualified Preview that the run prepared.
    def preview
      native_preview
    end

    # Sends the switch, then waits for the Outcome. The limit ends the wait only: then
    # Run#outcome waits again.
    def commit(timeout: nil)
      native_commit(Front.milliseconds(timeout))
    end

    # Aborts before the switch and gives up the locks. Returns the RunStatus.
    def stop
      native_stop
    end

    def inspect
      "#<#{self.class} #{run.id}>"
    end
  end

  # The status of a run, from the journal.
  class RunStatus
    # The ID of the run.
    attr_reader :id
    # Such as "admitted", "committed", "satisfied" or "in-doubt".
    attr_reader :state
    attr_reader :attempts

    def initialize(id, state, attempts)
      @id = id
      @state = state
      @attempts = attempts
      freeze
    end
    private_class_method :new

    def inspect
      "#<#{self.class} #{id} #{state} attempts=#{attempts}>"
    end
  end

  # A durable run. Adaptor#run finds it from its ID, also in another process.
  class Run
    attr_reader :id

    # The RunStatus. It reads only the journal.
    def status
      native_status
    end

    # Continues the run until it has an Outcome or is in doubt. The limit ends the wait only.
    def outcome(timeout: nil)
      native_outcome(Front.milliseconds(timeout))
    end

    # Asks the core to stop the run at the next safe point. Returns the RunStatus.
    def stop
      native_stop
    end

    def ==(other)
      other.is_a?(Run) && id == other.id
    end
    alias eql? ==

    def hash
      [Run, id].hash
    end

    def inspect
      "#<#{self.class} #{id}>"
    end
  end

  # The outcome of a run.
  class Outcome
    # The attempt that committed, or nil.
    attr_reader :attempt

    # True when the run committed. False when the device already had the values.
    def committed?
      @committed
    end

    # The Run of the outcome.
    def run
      native_run
    end

    # Accepts the steps of the revert that have no inverse.
    def accept_irreversible
      native_accept_irreversible
    end

    # Accepts a revert that runs as ordered groups.
    def accept_ordered
      native_accept_ordered
    end

    # Refuses each step of the revert that has no inverse, also after an accept.
    def forbid_irreversible
      native_forbid_irreversible
    end

    # A new transaction that restores the values before the run, and its Outcome.
    def revert(timeout: nil)
      native_revert(Front.milliseconds(timeout))
    end

    def inspect
      "#<#{self.class} committed=#{committed?} attempt=#{attempt.inspect}>"
    end
  end

  # A device in memory with one pool, for tests. Give it to Profile.fixture, or answer the
  # requests of your own driver with #answer.
  class FixtureDevice
    # The members are pairs of a full name and a ratio, or a Hash.
    def self.with_pool(pool, members)
      Front.load_native
      native_with_pool(pool, members)
    end

    # A copy that verifies its transport, so it carries secrets.
    def verified
      native_verified
    end

    def add_monitor(name, interval)
      native_add_monitor(name, interval)
    end

    # Adds an access profile, applied, with a policy of two items: "<profile>_ent" with the
    # caption "Start", and "<profile>_end" with "Allow". A change of an item is an apply cycle,
    # so with another change it makes a switch.
    def add_portal(profile)
      native_add_portal(profile)
    end

    # Adds a virtual server that uses the profile, so traffic uses it.
    def serve(virtual_server, profile)
      native_serve(virtual_server, profile)
    end

    # The number of profiles of a virtual server.
    def virtual_profiles(virtual_server)
      native_virtual_profiles(virtual_server)
    end

    # The number of lock and token data groups on the device.
    def locks
      native_locks
    end

    # The ratio of a member, or nil.
    def ratio(pool, member)
      native_ratio(pool, member)
    end

    # True once a monitor has a password. The fixture never gives it back.
    def password?(monitor)
      native_has_password(monitor)
    end

    def commits
      native_commits
    end

    # The number of requests that were not a GET.
    def writes
      native_writes
    end

    # Answers a RestRequest that your driver got, during that call of the driver. The driver
    # then returns anything: the library uses this answer.
    def answer(request)
      native_answer(request)
    end

    def inspect
      "#<#{self.class}>"
    end
  end
end
