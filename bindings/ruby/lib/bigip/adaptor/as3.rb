# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"

module BigIP
  # A word that this version knows is a Symbol, such as <tt>:create</tt>. A word of a later version is a String.
  module As3Words # :nodoc:
    EFFECTS = %w[create change delete].freeze
    STATES = %w[removed left].freeze
    REASONS = %w[was-there-before other-request no-tenant-in-name in-doubt no-access failed].freeze

    def self.read(words, text)
      words.include?(text) ? text.tr("-", "_").to_sym : text&.freeze
    end
  end
  private_constant :As3Words

  # One object that a request to AS3 makes, changes or deletes. It has no value.
  class TenantChange
    # <tt>:create</tt>, <tt>:change</tt> or <tt>:delete</tt>.
    attr_reader :effect
    # The kind, such as "ltm/pool". Device#key makes the Key from the kind and the path.
    attr_reader :kind
    # The full path.
    attr_reader :path
    # The properties that change, with their names in tmsh.
    attr_reader :properties

    def initialize(fields)
      @effect = As3Words.read(As3Words::EFFECTS, fields.fetch("effect"))
      @kind = fields.fetch("kind").freeze
      @path = fields.fetch("path").freeze
      @properties = fields.fetch("properties").each(&:freeze).freeze
      @only_secrets = fields.fetch("only_secrets")
      freeze
    end
    private_class_method :new

    def self.from_h(fields) # :nodoc:
      new(fields)
    end

    # True when only secrets differ. AS3 encrypts a secret again for each request, so the secret
    # can be the same one.
    def only_secrets?
      @only_secrets
    end

    def to_s
      "#{effect} #{kind} #{path}"
    end

    def inspect
      "#<#{self.class} #{self}>"
    end
  end

  # What a comparison found for one AS3 tenant.
  class TenantReview
    attr_reader :tenant
    # The version of AS3, such as "3.56.0-10".
    attr_reader :version
    # The key of the stored declaration, or nil.
    attr_reader :lock_key
    # Each TenantChange of the request.
    attr_reader :changes
    # How the device differs from the last declaration before the request: each TenantChange.
    attr_reader :drift

    def initialize(fields)
      @tenant = fields.fetch("tenant").freeze
      @version = fields.fetch("version").freeze
      @lock_key = fields["lock_key"]&.freeze
      @changes = fields.fetch("changes").map { |change| TenantChange.from_h(change) }.freeze
      @drift = fields.fetch("drift").map { |change| TenantChange.from_h(change) }.freeze
      freeze
    end
    private_class_method :new

    def self.from_h(fields) # :nodoc:
      new(fields)
    end

    def inspect
      "#<#{self.class} #{tenant} changes=#{changes.size} drift=#{drift.size}>"
    end
  end

  # A temporary file that an AS3 deployment made.
  class TemporaryFile
    attr_reader :path
    # <tt>:removed</tt> or <tt>:left</tt>.
    attr_reader :state
    # Why the file stays, or nil: <tt>:was_there_before</tt>, <tt>:other_request</tt>,
    # <tt>:no_tenant_in_name</tt>, <tt>:in_doubt</tt>, <tt>:no_access</tt> or <tt>:failed</tt>.
    attr_reader :reason

    def initialize(fields)
      @path = fields.fetch("path").freeze
      @state = As3Words.read(As3Words::STATES, fields.fetch("state"))
      @reason = As3Words.read(As3Words::REASONS, fields["reason"])
      freeze
    end
    private_class_method :new

    def self.from_h(fields) # :nodoc:
      new(fields)
    end

    def inspect
      "#<#{self.class} #{path} #{state}>"
    end
  end

  # An application that FAST rendered. Device#fast_render gives it.
  class FastApplication
    # The name of the template, such as "examples/simple_tcp".
    attr_reader :template
    # The tenant, which is also the partition.
    attr_reader :tenant
    # The name of the application in the tenant.
    attr_reader :name
    # The AS3 declaration with only this application, as JSON with a token for each secret.
    attr_reader :declaration

    def inspect
      "#<#{self.class} #{template} /#{tenant}/#{name}>"
    end
  end

  class Device
    # Plans the deployment of one tenant of an AS3 declaration, a Hash or its JSON text. AS3 owns the
    # full partition of the tenant, and deletes each object that is there and not in the declaration.
    # A declaration has a token in place of each secret, such as
    # <tt>{"secret": "probe", "version": "1"}</tt>. Call Transaction#compare before the preview or
    # the commit. No I/O.
    def as3_workload(declaration, tenant, owner:, request_id: nil)
      native_as3_workload(json_text(declaration), tenant, owner, request_id)
    end

    # Plans the removal of an AS3 tenant with each object in its partition. No I/O.
    def as3_retirement(tenant, owner:, request_id: nil)
      native_as3_retirement(tenant, owner, request_id)
    end

    # Renders a template of FAST on the device, and returns the FastApplication. The request is a
    # Hash with "name" and "parameters", or its JSON text. FAST makes no application, and gets a marker
    # in place of each secret.
    def fast_render(request, timeout: nil)
      native_fast_render(json_text(request), AdaptorNative.milliseconds(timeout))
    end

    # Plans the deployment of a FastApplication. AS3 deploys it with the other applications of the
    # tenant, as the device has them. No I/O.
    def fast_workload(application, owner:, request_id: nil)
      native_fast_workload(application, owner, request_id)
    end

    # Plans the removal of one application of FAST. The others of the tenant stay. The last one goes
    # with #as3_retirement. No I/O.
    def fast_retirement(tenant, application, owner:, request_id: nil)
      native_fast_retirement(tenant, application, owner, request_id)
    end

    private

    def json_text(document)
      document.is_a?(String) ? document : JSON.generate(document)
    end
  end

  class Transaction
    # Compares each AS3 tenant with the device, and reads the baselines as #load does. AS3 makes and
    # removes objects of its own for a comparison, and a protected input goes to the device. So the
    # account needs permission to change it.
    def compare(timeout: nil)
      native_compare(AdaptorNative.milliseconds(timeout))
    end

    # The TenantReview of each AS3 tenant, from the last #compare. No I/O.
    def tenant_reviews
      JSON.parse(native_tenant_reviews).map { |review| TenantReview.from_h(review) }.freeze
    end
  end

  class Run
    # Each TemporaryFile that the AS3 deployment made. Empty while the run has no result. It reads
    # only the journal.
    def temporary_files
      JSON.parse(native_temporary_files).map { |file| TemporaryFile.from_h(file) }.freeze
    end
  end
end
