# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"

module BigIP
  # The native HTTP status, headers and body. A header name can occur more than one time.
  class RestResponse
    attr_reader :status, :headers, :body

    def initialize(fields)
      @status = fields.fetch("status")
      @headers = fields.fetch("headers").map { |key, value| [key.freeze, value.freeze].freeze }.freeze
      @body = if fields.key?("body_base64")
                fields.fetch("body_base64").unpack1("m0")
              else
                case fields.fetch("encoding")
                when "base64" then fields.fetch("body").unpack1("m0")
                when "text" then fields.fetch("body").b
                when "json" then JSON.generate(fields.fetch("body")).b
                else raise IOError, "unknown BIG-IP response encoding"
                end
              end.freeze
    end

    # Decodes the body as JSON.
    def json
      JSON.parse(body)
    end

    # Returns all the values of a header. The name is not case-sensitive.
    def header_values(name)
      headers.select { |key, _| key.casecmp?(name) }.map(&:last)
    end
  end

  # A bounded projection of running configuration, with copied Observations for discovery.
  class RestInventory
    attr_reader :authority, :member, :version, :build, :read_at, :observations

    def initialize(record, native_observations: nil) # :nodoc:
      @authority = record.fetch("authority").freeze
      @member = record.fetch("member").freeze
      @version = record.fetch("version").freeze
      @build = record.fetch("build").freeze
      @read_at = Time.at(Rational(record.fetch("read_at_ms"), 1000)).utc.freeze
      @observations = (native_observations || record.fetch("observations").map { |row| Observation.from_projection(row) }).freeze
      freeze
    end
  end

  module RestInput # :nodoc:
    def self.bind(template, parameters, query)
      values = query.transform_keys(&:to_s)
      raise ArgumentError, "route queries accept one value per name" unless values.size == query.size

      { route: template, parameters: parameters.map(&:to_s), query: values.transform_values(&:to_s) }
    end
  end
  private_constant :RestInput

  # A catalogue route with its parameters, on the connection of a RestDriver. RestDriver#route makes
  # it.
  class RestRoute
    attr_reader :template, :parameters

    # Encodes a v21 route template, its parameters and a query. Opens no connection.
    def self.request_target(template, *parameters, query: {})
      Protocol.invoke("rest_bind", RestInput.bind(template, parameters, query))
    end

    def initialize(driver, template, parameters, providers, timeout) # :nodoc:
      @driver = driver
      @template = template.dup.freeze
      @parameters = parameters.map { |value| value.to_s.dup.freeze }.freeze
      @providers = providers
      @timeout = timeout
      freeze
    end

    def inspect
      "#<#{self.class} template=#{template.inspect} parameters=#{parameters.inspect}>"
    end

    # Sends a GET request and returns a RestResponse.
    def get(query = {})
      request("GET", query)
    end

    # Sends a HEAD request and returns a RestResponse.
    def head(query = {})
      request("HEAD", query)
    end

    # Sends an OPTIONS request and returns a RestResponse. The Allow header gives the
    # methods of the route.
    def options(query = {})
      request("OPTIONS", query)
    end

    # Returns the encoded request target. Opens no connection.
    def request_target(query = {})
      self.class.request_target(template, *parameters, query: query)
    end

    private

    def request(method, query)
      input = RestInput.bind(template, parameters, query).merge(method: method)
      RestResponse.new(Protocol.invoke("rest_inspect", input, driver: @driver, providers: @providers, timeout: @timeout))
    end
  end
end
