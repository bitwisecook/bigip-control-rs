# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"
require_relative "native"
require_relative "persistence"
require_relative "../profile/timing"
require_relative "rrd_archive"
require_relative "encrypted_ucs"

  # The copy that traffic uses in the place of an original. The version is the digest of its state,
  # which changes with each change of the copy.
  PresentCopy = Struct.new(:key, :version)

module BigIP
  # What a cache of a device holds now. Device#caches gives it.
  #
  # +entries+:: the answers that it keeps
  # +bytes+:: their approximate size
  # +hits+:: the answers that it gave
  # +misses+:: the questions that it asked the device
  # +writes+:: the writes that run or are in doubt. While there is one, the device answers
  CacheStatus = Struct.new(:entries, :bytes, :hits, :misses, :writes)

  # What the account of a connection can see. Device#access gives it.
  class AccountAccess
    # The name of the account.
    attr_reader :account
    # The shell of the account, such as "bash", or empty text.
    attr_reader :shell
    # A frozen Hash from each partition to the role. "all-partitions" is every partition.
    attr_reader :roles

    def initialize(record) # :nodoc:
      @account = record.fetch("account").freeze
      @shell = record["shell"].to_s.freeze
      @roles = AdaptorNative.deep_freeze(record.fetch("roles"))
      @sees_all_partitions = record.fetch("sees_all_partitions")
      freeze
    end

    # Whether the account sees every partition.
    def sees_all_partitions?
      @sees_all_partitions
    end
  end

  # +BigIP::Adaptor::Device+ is a handle for one authority. Adaptor#device
  # returns it. The BigIP::Device constant refers to the same class.
  # Device#key builds an object key without a read. Device#load reads one key,
  # a kind, or the objects reached by the given link paths. It returns a
  # {BigIP::Adaptor::View}[rdoc-ref:BigIP::View] with the evidence from that call.
  # Device#transaction creates a {BigIP::Adaptor::Transaction}[rdoc-ref:BigIP::Transaction]
  # for this authority.
  #
  # == Device and load
  #
  # {rdoc-image:../../docs/guides/observation-flow.svg:An explicit load returns evidence for one view}[link:../docs/design/object-model.html#observation-flow-diagram]
  #
  # {Observation}[link:../python-api/glossary.html#term-Observation] ·
  # {Load semantics}[link:../docs/design/layers.html#load] ·
  # {Ruby device and view guide}[link:../bindings/ruby/docs/adaptor.html#device-and-view]
  #
  # == Load a listener and its default pool
  #
  # From the source tree or unpacked manual, use
  # <tt>ruby bindings/ruby/examples/adaptor/archive_evidence.rb</tt> with the gem installed.
  #
  # Expect <tt>snapshot present /Tenant/App/backend</tt>. The two lookups use the loaded view.
  #
  # {Download the complete example}[link:../bindings/ruby/examples/adaptor/archive_evidence.rb]
  #
  #   :include: adaptor/archive_evidence.rb
  class Device
    attr_reader :authority

    # Copies one original RRD image using a caller-qualified snapshot provider.
    # The provider implements +origin+ and +open(expected, dataset, max_bytes)+.
    # Its snapshot implements +read(limit)+ (binary String or nil at EOF), +receipt+ and +close+.
    # A finite provider deadline lets a cancelled copy close its snapshot when the callback returns.
    def rrd_archive(origin, dataset:, max_bytes:, provider:, timeout: nil)
      bytes, receipt = native_rrd_archive(origin, dataset, max_bytes, provider, AdaptorNative.milliseconds(timeout))
      RrdArchive.new(bytes, receipt)
    end

    # Streams an acknowledged encrypted UCS into private binary staging.
    # Publish it after the receipt is returned and the staging file is closed.
    def download_encrypted_ucs(request, staging, max_bytes:, timeout: nil)
      unless request.is_a?(EncryptedUCSRequest)
        raise TypeError, "request must be an EncryptedUCSRequest"
      end
      unless staging.respond_to?(:write) && staging.respond_to?(:flush)
        raise TypeError, "staging must respond to write and flush"
      end
      fields = [request.member, request.version, request.build, request.name, request.size, request.sha256]
      receipt = native_download_encrypted_ucs(fields, staging, max_bytes, AdaptorNative.milliseconds(timeout))
      EncryptedUCSReceipt.new(*receipt)
    end

    # The Key of an object, from its kind or its class and its full name. No I/O. Raises
    # InvalidError for a kind that the catalogue does not have.
    #
    #   device.key("ltm/pool", "/Common/web")
    def key(kind, name = "")
      native_key(kind.is_a?(Class) ? kind::KIND : kind, name)
    end

    # Loads fresh observations into a View: every object of each class or kind, and each object of a Key.
    #
    #   device.load(BigIP::Model::Ltm::Virtual, follow: ["default_pool.monitor"])
    #   device.load(pool)     # a Key, or an object to load again
    #
    # The view also has each object that a link path of +follow+ reaches: the names of the
    # methods, with a point between them. With +whole+, the account sees every partition, so a
    # missing object is absent. With +partial+, a kind that the device refuses does not fail the
    # load, and View#refused has it.
    def load(*targets, follow: [], whole: false, partial: false, timeout: nil)
      read_view(targets, follow, whole, partial, timeout, 0)
    end

    # Loads a View allowing kept answers within both age limits. The per-read
    # +max_age:+ is in seconds. Use #load for fresh observations. Qualification,
    # readback and recovery use fresh evidence.
    #
    #   device.load_kept(pool, max_age: 10)
    def load_kept(*targets, max_age:, follow: [], whole: false, partial: false, timeout: nil)
      read_view(targets, follow, whole, partial, timeout, AdaptorNative.cache_age_ms(max_age))
    end

    def read_view(targets, follow, whole, partial, timeout, max_age)
      kinds, keys = targets.flatten.partition { |target| target.is_a?(Class) || target.is_a?(String) }
      kinds = kinds.map { |kind| kind.is_a?(Class) ? kind::KIND : kind }
      keys = keys.map { |target| Model::Kinds.key_of(target) }
      follow = Array(follow).map { |path| path.to_s.tr("_", "-") }
      authority, observations, differences, handle =
        native_load(kinds, keys, follow, whole ? true : false, partial ? true : false,
                    AdaptorNative.milliseconds(timeout), max_age)
      View.__send__(:new, authority, observations, differences, handle)
    end
    private :read_view

    # Reads the Key of each object of a class or a kind, without its settings. The device answers.
    #
    #   device.names(BigIP::Model::Ltm::Pool).each { |pool| puts pool.name }
    def names(kind, timeout: nil)
      read_names(kind, timeout, 0)
    end

    # As #names, and permits kept answers by the rule of #load_kept.
    def names_kept(kind, max_age:, timeout: nil)
      read_names(kind, timeout, AdaptorNative.cache_age_ms(max_age))
    end

    def read_names(kind, timeout, max_age)
      native_names(kind.is_a?(Class) ? kind::KIND : kind, AdaptorNative.milliseconds(timeout), max_age)
    end
    private :read_names

    # The PresentCopy that traffic uses in the place of a WAF policy or an access profile, after a
    # change through a copy. It is nil if traffic uses the object itself, or neither.
    def present_copy(original, timeout: nil)
      copy = native_present_copy(Model::Kinds.key_of(original), AdaptorNative.milliseconds(timeout))
      copy && PresentCopy.new(*copy).freeze
    end

    # The CacheStatus of each cache in the driver, an inner cache before the outer one. No I/O.
    def caches
      native_caches.map { |numbers| CacheStatus.new(*numbers).freeze }.freeze
    end

    # Empties each cache of the device, for example after a change in the Configuration utility.
    def clear_caches
      native_clear_caches
      self
    end

    # Reads the version and the build, as a DeviceIdentity with no member. It is one small read, so it also shows if
    # the device answers. An archive raises an error.
    def identity(timeout: nil)
      DeviceIdentity.new(JSON.parse(native_identity(AdaptorNative.milliseconds(timeout))))
    end

    # Reads what the account of the first connection can see, as an AccountAccess. Nil for a device
    # without an account, such as an archive.
    def access(timeout: nil)
      found = JSON.parse(native_access(AdaptorNative.milliseconds(timeout)))
      found && AccountAccess.new(found)
    end

    # Reads statistics joined to a View from this device. Returns a Hash with samples and diagnostics.
    def statistics(view, kind, timeout: nil)
      raise TypeError, "expected a BigIP::View, not #{view.class}" unless view.is_a?(View)

      JSON.parse(native_statistics(view.native_handle, kind.is_a?(Class) ? kind::KIND : kind, AdaptorNative.milliseconds(timeout)))
    end

    # Counts scoped records through a protected tmsh driver. Returns a
    # PersistenceCount with verified device identity and no raw keys or records.
    def persistence_count(query, timeout: nil)
      raise TypeError, "expected a BigIP::PersistenceQuery" unless query.is_a?(PersistenceQuery)

      limit = AdaptorNative.milliseconds(timeout)
      PersistenceCount.new(JSON.parse(native_persistence_count(JSON.generate(query.native), limit)))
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

      native_adopt(refs(keys), owner, Array(managed), actor, approval, expected&.native_handle,
                   AdaptorNative.milliseconds(timeout))
    end

    # The Claim of each key, or nil. Reads the journal only.
    def claims(keys)
      native_claims(refs(keys))
    end

    # Ends the management of objects by their owner, and leaves the objects in place. Returns the
    # Claim that ended for each key. Raises NotFoundError (bigip.ownership.none) for an object
    # with no claim. Reads and writes the journal only.
    def relinquish(keys, owner:, actor:, approval:)
      native_relinquish(refs(keys), owner, actor, approval)
    end

    # Drafts a Declarative API workload from JSON. No I/O.
    def declared_workload(document, owner:, request_id: nil)
      native_declared_workload(document, owner, request_id)
    end

    # A Transaction from the stored form of a preview: a Hash, or its JSON text. Qualify reads
    # again.
    def restore(stored)
      native_restore(stored.is_a?(String) ? stored : JSON.generate(stored))
    end

    def inspect
      "#<#{self.class} #{authority}>"
    end

    private

    def refs(targets)
      [targets].flatten.map { |target| Model::Kinds.key_of(target) }
    end
  end
end
