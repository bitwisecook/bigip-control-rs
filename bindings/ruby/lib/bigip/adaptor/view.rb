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

    def self.from_projection(name, field) # :nodoc:
      state = field.fetch("state").to_sym
      typed = field["value"]
      value = state == :known ? projected_value(typed) : field["raw"]&.freeze
      new(name.freeze, state, value, typed && typed.fetch("type").to_sym)
    end

    # The field of a report, where a JSON value has the type.
    def self.from_report(name, field) # :nodoc:
      state = field.fetch("state").to_sym
      value = field["value"]
      value = JSON.generate(value) if state == :opaque && !value.is_a?(String)
      type = case value
             when Integer then :integer
             when true, false then :flag
             when Array then :list
             when String then :text
             end
      new(name, state, AdaptorNative.deep_freeze(value), state == :known ? type : nil)
    end

    def self.projected_value(typed)
      value = typed.fetch("value")
      case typed.fetch("type")
      when "integer" then Integer(value, 10)
      when "list" then value.map { |item| projected_value(item) }.freeze
      else value.freeze
      end
    end
    private_class_method :projected_value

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

  # Records the evidence for one object in a View. Use View#observation to
  # find it by key. The observation records its key, source, presence, revision
  # when available, fields and parts. Reading these values uses saved evidence
  # from the load.
  #
  # Check Observation#presence before you use an object's fields. For example,
  # +:present+ establishes a matching object. +:unknown+ leaves presence
  # unresolved. Observation#field returns a Field or +nil+ if the source did not
  # give it. Test the field state before using its value.
  #
  # == Observation and source
  #
  # {rdoc-image:../../docs/guides/observation-flow.svg:An observation stays with its loaded view}[link:../docs/design/object-model.html#observation-flow-diagram]
  #
  # {Observation}[link:../python-api/glossary.html#term-Observation] ·
  # {Evidence and provenance}[link:../docs/design/object-model.html#read-evidence-and-draft-changes] ·
  # {Read a saved topology}[link:../bindings/ruby/docs/archive-observation.html]
  #
  # == Read the saved presence
  #
  # From the source tree or unpacked manual, use
  # <tt>ruby bindings/ruby/examples/adaptor/archive_evidence.rb</tt> with the gem installed.
  #
  # Expect <tt>snapshot present /Tenant/App/backend</tt>. The output describes the saved archive.
  #
  # {Download the complete example}[link:../bindings/ruby/examples/adaptor/archive_evidence.rb]
  #
  #   :include: adaptor/archive_evidence.rb
  class Observation
    # Object classification and any marker evidence. Kind is :system, :user, or :unknown.
    Classification = Struct.new(:kind, :field, :source, :revision)
    UNKNOWN_CLASSIFICATION = Classification.new(:unknown).freeze
    private_constant :UNKNOWN_CLASSIFICATION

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
    # A frozen Hash from each field with nested blocks, such as "explicit-proxy" of an HTTP profile, to
    # an Array of an Observation for each block. A field with one block gives at most one.
    attr_reader :blocks
    # A frozen Hash from each field that another driver of the device gave, because the driver of
    # #source does not give it, to that driver.
    attr_reader :sources
    # A frozen Hash from each field that another driver gives with a different value to an Array
    # of [driver, Field]. The field keeps the value of the first driver in the order of the profile.
    attr_reader :differences

    # Frozen Classification from the pinned observation, also on projected inventory rows.
    attr_reader :classification

    def initialize(key, source, presence, revision, fields, parts, blocks, sources, differences, evidence = nil)
      @key = key
      @source = source
      @presence = presence
      @revision = revision
      @fields = fields
      @parts = parts
      @blocks = blocks
      @sources = sources
      @differences = differences
      @classification = evidence ? Classification.new(*evidence).freeze : UNKNOWN_CLASSIFICATION
      freeze
    end
    private_class_method :new

    def self.from_projection(row, parent = nil) # :nodoc:
      identity = row.fetch("key")
      kind = identity.fetch("kind")
      name = identity.fetch("name")
      key = parent ? parent.part(kind, name) : AdaptorNative.key(kind, name)
      fields = row.fetch("fields").to_h { |field, state| [field, Field.from_projection(field, state)] }
      parts = row.fetch("parts").to_h { |part, record| [part, from_projection(record, key)] }
      revision = row["revision"]
      new(key, row.fetch("source").freeze, row.fetch("presence").to_sym,
          revision && Integer(revision, 10), fields.freeze, parts.freeze, {}.freeze, {}.freeze, {}.freeze)
    end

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

  # Configured certificate detail and unread files from one view.
  class CertificateFindings
    # Public key algorithm, size in bits and optional named curve.
    PublicKey = Struct.new(:algorithm, :bits, :curve)
    # A configured certificate with a one-based bundle position and UTC expiry.
    Certificate = Struct.new(:path, :position, :subject, :issuer, :expires_at, :key)
    # A configured file that could not supply per-certificate detail.
    UnreadFile = Struct.new(:path, :reason)

    # Readable certificates in file and bundle order.
    attr_reader :certificates
    # Configured files without readable detail.
    attr_reader :unread

    def initialize(certificates, unread) # :nodoc:
      @certificates = certificates.map do |path, position, subject, issuer, expires, key|
        seconds, nanos = expires
        expiry = Time.at(seconds, Rational(nanos, 1_000)).utc.freeze
        Certificate.new(path, position, subject, issuer, expiry, PublicKey.new(*key).freeze).freeze
      end.freeze
      @unread = unread.map { |path, reason| UnreadFile.new(path, reason).freeze }.freeze
      freeze
    end
  end

  # Effective settings resolved for one client or server SSL profile.
  class SSLProfileFinding
    # The qualified profile path.
    attr_reader :path
    # :clientside or :serverside.
    attr_reader :side
    # :suites, :group, or nil when unresolved.
    attr_reader :cipher_kind
    # A cipher suite expression or a qualified cipher group path.
    attr_reader :ciphers
    # Named groups. An empty array means none, while nil means unresolved.
    attr_reader :post_quantum_groups

    def initialize(path, side, cipher_kind, ciphers, post_quantum_groups) # :nodoc:
      @path = path
      @side = side
      @cipher_kind = cipher_kind
      @ciphers = ciphers
      @post_quantum_groups = post_quantum_groups
      freeze
    end
  end

  # Configured certificate file expiry from one completed load.
  class CertificateExpiryInventory
    # The source refusal to read this kind.
    Refusal = Struct.new(:error_class, :code, :message)
    # A missing expiry and the source reason and detail, when recorded.
    Unavailable = Struct.new(:state, :unread_reason, :detail)
    # One configured file. Exactly one of expires_at and unavailable is set.
    FileExpiry = Struct.new(:key, :expires_at, :unavailable)

    # The authority of the view.
    attr_reader :authority
    # Oldest answer time as a UTC Time, when the source provides it.
    attr_reader :read_at
    # The source refusal, or nil.
    attr_reader :refusal
    # Present or unresolved files in key order.
    attr_reader :files

    def initialize(authority, read_at, complete, refusal, files) # :nodoc:
      @authority = authority
      @read_at = timestamp(read_at)
      @complete = complete
      @refusal = Refusal.new(*refusal).freeze if refusal
      @files = files.map do |key, expires, state, reason, detail|
        unavailable = expires ? nil : Unavailable.new(state, reason, detail).freeze
        FileExpiry.new(key, timestamp(expires), unavailable).freeze
      end.freeze
      freeze
    end

    # True if the source covered the kind across all partitions without a refusal.
    def complete?
      @complete
    end

    private

    def timestamp(time)
      Time.at(*time, :nanosecond).utc.freeze if time
    end
  end

  # +BigIP::Adaptor::View+ holds the evidence from one load. It never changes.
  # Reading it does no I/O. Enumerate the objects in key order. Each object has
  # the class of its kind, such as BigIP::Model::Ltm::Pool.
  class View
    include Enumerable

    attr_reader :authority
    # Each Observation, in key order: the facts of each object with the driver and the state of each
    # field. An object that a read proved absent also has one.
    attr_reader :observations
    # Each SourceDifference: each field that two drivers of the device give with different values,
    # in key order, the parts after their object.
    attr_reader :differences

    def initialize(authority, observations, differences, handle = nil)
      @authority = authority
      @observations = observations
      @index = {}
      index(observations)
      @index.freeze
      @differences = SourceDifference.from_entries(differences)
      @handle = handle
      freeze
    end
    private_class_method :new

    # The native view. Requires a view from a load.
    def native_handle # :nodoc:
      @handle or raise ArgumentError, "the view is not from a load"
    end

    # The Time of the oldest answer in the view, or nil for an archive. Without a kept answer, it is the
    # time of the load.
    def read_at
      milliseconds = @handle&.read_at
      milliseconds && Time.at(milliseconds / 1000, milliseconds % 1000, :millisecond)
    end

    # Each object of a kind, as a frozen Hash from its full name. An empty Hash is a proof that the
    # device has none: a kind that the view does not have in full raises an error.
    #
    #   view.all(BigIP::Model::Ltm::Pool).each_value { |pool| puts pool.name }
    def all(type)
      native_handle.check_kind(type::KIND)
      present.each_with_object({}) do |observation, found|
        found[observation.key.name] = type.new(self, observation) if observation.key.kind == type::KIND
      end.freeze
    end

    # One object, by its class and its full name, or by its Key. The only object of its kind needs
    # no name. Nil if the device does not have it. Raises NotLoadedError if the view cannot tell.
    #
    #   view[BigIP::Model::Ltm::Pool, "/Common/web"]
    def [](type, name = "")
      key = type.is_a?(Class) ? type.ref(name) : Model::Kinds.key_of(type)
      found = @index[key]
      return Model::Kinds.object(self, key) if found && found.presence != :absent

      owner = key
      owner = owner.parent while owner.parent
      native_handle.check_object(owner.kind, owner.name)
      nil
    end

    # The same as #[], and an object that the device does not have raises NotFoundError, or gives
    # the value of the block.
    def fetch(type, name = "")
      found = self[type, name]
      return found if found
      return yield if block_given?

      shown = type.is_a?(Class) ? "#{type::KIND} #{name}".strip : type
      raise Model::Kinds.error("bigip.view.not-found", "#{authority} has no #{shown}", "not-found")
    end

    # The Observation of a Key or of an object, also of a part, or nil if the view does not have it.
    def observation(target)
      @index[Model::Kinds.key_of(target)]
    end

    # Each kind that the device refused in a partial load, as a frozen Hash to its error.
    def refused
      native_handle.refused
    end

    # Projects certificate and public key detail without I/O.
    # The loaded view supplies coverage. Observe a handshake to identify a served certificate.
    def certificate_findings
      CertificateFindings.new(*native_handle.certificate_findings)
    end

    # Resolves effective cipher settings and post-quantum groups without I/O.
    # Include the parent profiles, cipher groups and cipher rules in the load.
    def ssl_profile_findings
      native_handle.ssl_profile_findings.map { |row| SSLProfileFinding.new(*row) }.freeze
    end

    # Projects certificate file expiry from this view without I/O.
    # Load the certificate file kind to obtain inventory coverage.
    def certificate_expiry_inventory
      CertificateExpiryInventory.new(*native_handle.certificate_expiry)
    end

    def each
      return enum_for(:each) { size } unless block_given?

      present.each { |observation| yield Model::Kinds.object(self, observation.key) }
      self
    end

    # The number of the objects.
    def size
      present.size
    end
    alias length size

    def inspect
      "#<#{self.class} #{authority} size=#{size}>"
    end

    private

    def present
      @observations.reject { |observation| observation.presence == :absent }
    end

    def index(observations)
      observations.each do |observation|
        @index[observation.key] = observation
        index(observation.parts.each_value)
        observation.blocks.each_value { |blocks| index(blocks) }
      end
    end
  end
end
