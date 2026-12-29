# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
  # Identities and evidence used by ConnectedEstate#workload_associations.
  module WorkloadAssociations
    # A workload named within an authoritative provider.
    WorkloadId = Struct.new(:provider, :name, keyword_init: true)

    # An observation key, with the authority that owns it and any parent in +key+.
    ObjectId = Struct.new(:authority, :key, keyword_init: true)

    # One relationship. +ambiguity+ is nil for a definite match.
    Match = Struct.new(:workload, :object, :ambiguity, keyword_init: true)

    # Coverage from one source. A nil +partial_reason+ declares complete coverage.
    # Only a partial source with no matches may omit its revision.
    Source = Struct.new(:source, :revision, :matches, :partial_reason, keyword_init: true)

    # The normalized lookup and independent coverage from each source.
    Report = Struct.new(:lookup, :sources, keyword_init: true)
  end

  # Read-only lookups across the authorities registered in an adaptor.
  class ConnectedEstate
    def initialize(&lookup) # :nodoc:
      @lookup = lookup
    end

    # Resolve a WorkloadAssociations::WorkloadId or WorkloadAssociations::ObjectId.
    # The block runs on the calling Ruby thread with the selected identity. It
    # returns an array of WorkloadAssociations::Source values, including any
    # partial sources. An empty array indicates no source coverage.
    #
    # +timeout:+ is in seconds. Bound any I/O in the block itself. The SDK
    # checks the deadline before the block and rejects late results.
    # The report and its values are frozen. Lookup evidence grants no write rights.
    def workload_associations(lookup, timeout: nil, &resolver)
      raise ArgumentError, "a workload association resolver block is required" unless resolver

      request = encode_lookup(lookup)
      resolve = ->(selector) { encode_sources(resolver.call(decode_lookup(selector))) }
      selected, sources = @lookup.call(request, resolve, AdaptorNative.milliseconds(timeout))
      WorkloadAssociations::Report.new(
        lookup: decode_lookup(selected),
        sources: sources.map { |source| decode_source(source) }.freeze,
      ).freeze
    end

    private

    def encode_lookup(lookup)
      case lookup
      when WorkloadAssociations::WorkloadId
        [:workload, lookup.provider, lookup.name]
      when WorkloadAssociations::ObjectId
        [:object, lookup.authority, lookup.key]
      else
        raise TypeError, "expected a WorkloadAssociations::WorkloadId or WorkloadAssociations::ObjectId"
      end
    end

    def decode_lookup(selector)
      kind, scope, subject = selector
      if kind == :workload
        WorkloadAssociations::WorkloadId.new(provider: scope, name: subject).freeze
      else
        WorkloadAssociations::ObjectId.new(authority: scope, key: subject).freeze
      end
    end

    def encode_sources(sources)
      raise TypeError, "the resolver must return an Array of sources" unless sources.is_a?(Array)

      sources.map do |source|
        unless source.is_a?(WorkloadAssociations::Source) && source.matches.is_a?(Array)
          raise TypeError, "expected a WorkloadAssociations::Source with an Array of matches"
        end
        [source.source, source.revision, source.partial_reason, source.matches.map { |row| encode_match(row) }]
      end
    end

    def encode_match(row)
      unless row.is_a?(WorkloadAssociations::Match) &&
             row.workload.is_a?(WorkloadAssociations::WorkloadId) &&
             row.object.is_a?(WorkloadAssociations::ObjectId)
        raise TypeError, "expected an association with a workload and an authority-qualified object"
      end
      [row.workload.provider, row.workload.name, row.object.authority, row.object.key, row.ambiguity]
    end

    def decode_source(entry)
      name, revision, partial, matches = entry
      rows = matches.map do |provider, workload, authority, key, ambiguity|
        WorkloadAssociations::Match.new(
          workload: WorkloadAssociations::WorkloadId.new(provider: provider, name: workload).freeze,
          object: WorkloadAssociations::ObjectId.new(authority: authority, key: key).freeze,
          ambiguity: ambiguity,
        ).freeze
      end
      WorkloadAssociations::Source.new(
        source: name, revision: revision, partial_reason: partial, matches: rows.freeze,
      ).freeze
    end
  end
end
