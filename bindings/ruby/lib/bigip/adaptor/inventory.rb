# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"

module BigIP
  # A bounded projection of one running collection.
  InventoryRequest = Struct.new(:authority, :kind, :partition, :fields, :page_size, :max_rows, keyword_init: true) do
    def initialize(authority:, kind:, partition:, fields: [], page_size: 100, max_rows: 1000)
      raise ArgumentError, "page_size must be 1 through 500" unless page_size.is_a?(Integer) && (1..500).cover?(page_size)
      raise ArgumentError, "max_rows must be positive" unless max_rows.is_a?(Integer) && max_rows.positive?

      super(authority: authority, kind: kind, partition: partition, fields: InventoryScan.field_list(fields),
            page_size: page_size, max_rows: max_rows)
      freeze
    end
  end

  # Builders for predicates evaluated on one retained inventory revision.
  module InventorySearch
    module_function

    # Match a substring, optionally allowing edits in the whole name.
    def name(text, max_edits: 0)
      {type: "name", text: text, max_edits: max_edits}
    end

    # Compare one field using its exact SDK value type.
    def equals(field, value)
      comparison(field, "equals", typed(value))
    end

    # Find a substring in an observed text value or its list elements.
    def text(field, value)
      comparison(field, "text-contains", value)
    end

    # Find a substring in an opaque field without interpreting its type.
    def opaque(field, value)
      comparison(field, "opaque-contains", value)
    end

    # Match an explicitly reported null.
    def null(field)
      {type: "field", field: field, test: {match: "null"}}
    end

    # Match a field reported as unset.
    def unset(field)
      {type: "field", field: field, test: {match: "unset"}}
    end

    # Match an IP in a typed address or endpoint. A numeric domain
    # requires that exact domain, including zero.
    def address(ip, field: nil, route_domain: :any)
      domain = case route_domain
               when :any, :unqualified then {mode: route_domain.to_s}
               when Integer then {mode: "exact", id: route_domain}
               else raise ArgumentError, "route_domain must be :any, :unqualified or an integer"
               end
      {type: "address", ip: ip.to_s, field: field, route_domain: domain}
    end

    def comparison(field, mode, value) # :nodoc:
      {type: "field", field: field, test: {match: mode, value: value}}
    end
    private_class_method :comparison

    def typed(value) # :nodoc:
      type, contents = case value
                       when String then ["text", value]
                       when Integer then ["integer", value.to_s]
                       when true, false then ["flag", value]
                       when Address then ["address", value.to_s]
                       when Endpoint then ["endpoint", value.to_s]
                       when Array then ["list", value.map { |item| typed(item) }]
                       else raise TypeError, "expected a typed inventory comparison value"
                       end
      {type: type, value: contents}
    end
    private_class_method :typed
  end

  # A continuation tied to exactly one scan.
  class InventoryCursor; end

  # Owned observations and the optional continuation of a local scan.
  InventoryPage = Struct.new(:rows, :next_cursor)
  # A configuration link and its captured target, when available.
  InventoryLink = Struct.new(:state, :target)

  # An indexed query that can outlive its snapshot.
  class InventoryScan
    def self.field_list(fields) # :nodoc:
      unless fields.is_a?(Array) && fields.all? { |field| field.is_a?(String) }
        raise TypeError, "fields must be an array of catalogue field names"
      end
      fields.map { |field| field.dup.freeze }.freeze
    end

    # Reads a local page. A failed or interrupted page leaves its cursor usable.
    def page(limit, after: nil, timeout: nil)
      raise ArgumentError, "limit must be positive" unless limit.is_a?(Integer) && limit.positive?

      InventoryPage.new(*native_page(limit, after, AdaptorNative.milliseconds(timeout))).freeze
    end
  end

  # An immutable discovery snapshot of one verified running member.
  class InventorySnapshot
    def authority
      native_identity[0]
    end

    def member
      native_identity[1]
    end

    def version
      native_identity[2]
    end

    def build
      native_identity[3]
    end

    def read_at
      Time.at(native_identity[4] / 1000r).utc
    end

    # Looks up a captured Key or a kind and a name.
    def observation(key, name = nil)
      native_observation(name.nil? ? key : AdaptorNative.key(key, name))
    end

    # Follows a direct link within this snapshot without contacting the device.
    def link(key, field)
      InventoryLink.new(*native_link(key, field)).freeze
    end

    # Nil keeps all observed fields and an empty array keeps identity and provenance.
    def scan(kind, partition: nil, fields: nil, timeout: nil)
      native_scan(kind, partition, fields.nil? ? nil : InventoryScan.field_list(fields),
                  AdaptorNative.milliseconds(timeout))
    end

    # Search observed names and fields in the current revision. All criteria must match.
    def search(*criteria, kind: nil, partition: nil, fields: nil, timeout: nil)
      document = JSON.generate(kind: kind, partition: partition, criteria: criteria,
                               fields: fields.nil? ? nil : InventoryScan.field_list(fields))
      native_search(document, AdaptorNative.milliseconds(timeout))
    end
  end

  # One exact collection in an inventory set's original plan.
  InventoryScope = Struct.new(:kind, :partition, keyword_init: true)

  # A fixed plan with a connection to one verified REST member.
  class InventorySet
    # Refresh the selected collections. A failed or timed-out wait retains the prior revision.
    def refresh(scopes, timeout: nil)
      selected = scopes.map do |scope|
        raise TypeError, "expected BigIP::InventoryScope" unless scope.is_a?(InventoryScope)

        scope.to_a
      end
      native_refresh(selected, AdaptorNative.milliseconds(timeout))
    end

    # An immutable view for local queries, without contacting the device.
    def snapshot(timeout: nil)
      native_snapshot(AdaptorNative.milliseconds(timeout))
    end

    # One retained collection and its original capture time, without contacting the device.
    def projection(scope)
      raise TypeError, "expected BigIP::InventoryScope" unless scope.is_a?(InventoryScope)

      authority, member, version, build, millis, observations = native_projection(scope.kind, scope.partition)
      RestInventory.new({
        "authority" => authority, "member" => member, "version" => version,
        "build" => build, "read_at_ms" => millis
      }, native_observations: observations)
    end
  end

  class RestDriver
    # Captures related projections in one cancellable native wait.
    def inventory_snapshot(projections, providers: nil, timeout: nil)
      capture_inventory(:native_inventory_snapshot, projections, providers, timeout)
    end

    # Capture a fixed plan, retaining the native REST connection for scoped refresh.
    def inventory_set(projections, providers: nil, timeout: nil)
      capture_inventory(:native_inventory_set, projections, providers, timeout)
    end

    private

    def capture_inventory(method, projections, providers, timeout)
      unless providers.nil? || providers.is_a?(Providers)
        raise TypeError, "expected BigIP::Providers, not #{providers.class}"
      end

      requests = projections.map do |projection|
        unless projection.is_a?(InventoryRequest)
          raise TypeError, "expected BigIP::InventoryRequest, not #{projection.class}"
        end

        projection.to_a
      end
      AdaptorNative.load_native
      provider_spec = providers&.to_native
      provider_spec[0] = nil if provider_spec
      AdaptorNative.public_send(method, to_native, provider_spec, requests, AdaptorNative.milliseconds(timeout))
    end
  end
end
