# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"
require_relative "managed"

module BigIP
  # Read-only iControl REST connection settings.
  class RestDriver
    # Defaults to HTTPS with certificate verification.
    def initialize(host:, username:, password:, port: 443, verify_tls: true, timeout: 30)
      @configuration = {
        kind: "rest", host: host.dup.freeze, username: username.dup.freeze, password: password.dup.freeze,
        port: port, verify_tls: verify_tls, timeout_seconds: timeout
      }.freeze
    end

    # Select managed tmsh reads with the same HTTPS connection settings.
    def tmsh
      TmshRestDriver.new(@configuration)
    end

    # Bind managed reads over this REST connection.
    def adaptor(client, authority:)
      ReadAdaptor.new(client, @configuration, authority: authority)
    end

    # Bind a catalogue route over the shared Rust driver.
    def route(client, template, parameters)
      RestRoute.new(client, @configuration, template, parameters)
    end

    # Keep credentials out of the default object representation.
    def inspect
      "#<#{self.class} host=#{@configuration.fetch(:host).inspect} port=#{@configuration.fetch(:port)}>"
    end
  end

  # Read-only tmsh carrier configured by RestDriver#tmsh.
  class TmshRestDriver
    def initialize(connection)
      @configuration = connection.merge(tmsh: true).freeze
    end

    # Bind managed object reads over tmsh.
    def adaptor(client, authority:)
      ReadAdaptor.new(client, @configuration, authority: authority)
    end

    # Keep credentials out of the default object representation.
    def inspect
      "#<#{self.class} host=#{@configuration.fetch(:host).inspect} port=#{@configuration.fetch(:port)}>"
    end
  end

  # Native HTTP status, repeated headers and response bytes.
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

    # Parse the response body as a Ruby JSON value.
    def json
      JSON.parse(body)
    end

    # Return all values of a case-insensitive HTTP header name.
    def header_values(name)
      headers.filter_map { |key, value| value if key.casecmp?(name) }
    end
  end

  module RestInput
    def self.bind(template, parameters, query)
      values = query.transform_keys(&:to_s)
      raise ArgumentError, "route queries accept one value per name" unless values.size == query.size

      { route: template, parameters: parameters.map(&:to_s), query: values.transform_values(&:to_s) }
    end
  end
  private_constant :RestInput

  # A bound catalogue route. Positional parameters are qualified names.
  class RestRoute
    attr_reader :template, :parameters

    def initialize(client, configuration, template, parameters)
      @client = client
      @configuration = configuration
      @template = template.dup.freeze
      @parameters = parameters.map { |value| value.to_s.dup.freeze }.freeze
    end

    # Describe the bound route without exposing connection credentials.
    def inspect
      "#<#{self.class} template=#{template.inspect} parameters=#{parameters.inspect}>"
    end

    # Read a bound route with an optional query hash.
    def get(query = {})
      request("GET", query)
    end

    # Read HTTP response headers for a bound route.
    def head(query = {})
      request("HEAD", query)
    end

    # Read HTTP options for a bound route.
    def options(query = {})
      request("OPTIONS", query)
    end

    # Preview the encoded request target without connecting to the appliance.
    def request_target(query = {})
      @client.rest_request_target(template, *parameters, query: query)
    end

    private

    def request(method, query)
      input = RestInput.bind(template, parameters, query)
      fields = @client.invoke("rest_inspect", input.merge(driver: @configuration, method: method))
      RestResponse.new(fields)
    end
  end

  # Read-only index of the v21 catalogue on a connected appliance.
  class RestClient
    def initialize(client, driver)
      @client = client
      @driver = driver
    end

    # Bind a template with ordered path strings or ObjectPath values.
    def [](template, *parameters)
      @driver.route(@client, template, parameters)
    end
  end
end
