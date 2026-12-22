# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
  # One iControl REST request for an Exchange.
  #
  # The body can contain the value of a secret, so +inspect+ does not show it. Do not log it.
  # It is nil for a read. The library overwrites it after the call.
  class RestRequest
    # The target is the path and the query, without the host. The headers are a Hash, and have
    # no credentials.
    attr_reader :method, :target, :headers, :body

    def initialize(method, target, headers, body)
      @method = method.freeze
      @target = target.freeze
      @headers = headers.freeze
      @body = body
    end

    def inspect
      "#<#{self.class} method=#{method.inspect} target=#{target.inspect}>"
    end
  end

  # An exchange that you write, with your own HTTP client. It sends one RestRequest and returns
  # the answer. Give it to Connection.exchange:
  #
  #   exchange = BigIP::Exchange.new(verifies_tls: true) do |request|
  #     answer = http.send_request(request.method, request.target, request.body, request.headers)
  #     [answer.code, answer.to_hash, answer.body]
  #   end
  #   connection = BigIP::Connection.exchange(exchange)
  #   adaptor = BigIP::Adaptor.open({ "east" => BigIP::RestDriver.new(connection) })
  #
  # Or make a subclass with the method +call+:
  #
  #   class SessionExchange < BigIP::Exchange
  #     def initialize(http)
  #       super(verifies_tls: true)
  #       @http = http
  #     end
  #
  #     def call(request)
  #       answer = @http.send_request(request.method, request.target, request.body, request.headers)
  #       [answer.code, answer.to_hash, answer.body]
  #     end
  #   end
  #
  # The library makes each RestRequest, and decodes and checks each answer. The exchange adds the
  # credentials, sends the request one time, and returns an Array with the status, the headers
  # and the body, for each status. The headers are a Hash or an Array of pairs, and a value can
  # be an Array.
  #
  # Give +verifies_tls: true+ if the exchange verifies the certificate of the appliance. The
  # library sends a secret only through an exchange that does, because another host could read
  # it.
  #
  # If the exchange raises an exception, the library reports that the result is not known. The
  # exception is the +cause+ of the error, and its text is not in its message.
  #
  # The exchange needs the native module of this gem. Each call runs in its own
  # Ruby thread with the name "bigip-callbacks", so the exchange must be safe in threads.
  class Exchange
    # The sender is an object with the method +call+, or the block. A subclass that has the
    # method +call+ gives neither. Raises LoadError if the gem has no native module for this
    # Ruby.
    def initialize(sender = nil, verifies_tls: false, &block)
      raise ArgumentError, "give an object with the method call, or a block, not both" if sender && block
      if sender.nil? && block.nil? && self.class.instance_method(:call).owner == Exchange
        raise ArgumentError, "give an object with the method call, or a block, or make a subclass with call"
      end

      AdaptorNative.load_native
      @sender = sender || block
      @verifies_tls = verifies_tls ? true : false
    end

    # Sends one RestRequest, and returns [status, headers, body].
    def call(request)
      @sender.call(request)
    end

    # True if the exchange verifies the certificate of the appliance.
    def verifies_tls?
      @verifies_tls
    end

    # Omits the sender.
    def inspect
      "#<#{self.class}>"
    end
  end
end
