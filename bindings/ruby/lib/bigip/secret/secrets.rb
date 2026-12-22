# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
  # A secret is not available. The message never has the value.
  class SecretError < StandardError
    # Why, as a symbol:
    #
    # [:no_resolver] The driver has no resolver, or the agent has none for the kind.
    # [:not_found] The resolver does not have the secret.
    # [:resolver_failed] The resolver raised an exception, which is +cause+.
    # [:invalid_value] The value is empty, is not text or starts with $M$.
    # [:unknown_secret] The map has no secret with this name.
    # [:unknown_source] The map has no source with this name.
    # [:not_allowed] The source does not permit this application to use this location.
    # [:invalid_location] The location has an empty, "." or ".." part.
    # [:invalid_token] The token has text that is not permitted.
    attr_reader :reason

    def initialize(reason, message)
      @reason = reason
      super(message)
    end
  end

  # Says which secret a field uses. Put it in a plan in place of the value.
  class SecretToken
    attr_reader :secret, :source, :version

    # Builds the value from the Hash of a result.
    def self.from_projection(fields)
      new(fields.fetch("secret"), source: fields["source"], version: fields["version"])
    end

    # Without a source, the secret is a name that the resolver or the map of the agent
    # knows. With a source, it is a location in that source, for example
    # "kv/shop/probe#password".
    def initialize(secret, source: nil, version: nil)
      @secret, @source, @version = [secret, source, version].map { |text| text&.dup&.freeze }
      freeze
    end

    def to_h
      { source: source, secret: secret, version: version }.compact
    end

    def to_json(*arguments)
      to_h.to_json(*arguments)
    end

    def to_s
      text = secret.to_s
      text += " in #{source}" if source
      text += " version #{version}" if version
      text
    end

    def ==(other)
      other.is_a?(SecretToken) && to_h == other.to_h
    end
    alias eql? ==

    def hash
      to_h.hash
    end
  end

  # What a resolver needs to get one secret. Without a SecretMap, the location is the text
  # of the token, and the kind, the settings and the application are empty.
  class SecretLookup
    # Where the secret is, for example its path in a store or its name.
    attr_reader :location
    # The name of the source in the token or in the map, or an empty String.
    attr_reader :source
    # The version to get, or nil if the store selects it.
    attr_reader :version
    # The kind of the source in the map, for example "vault".
    attr_reader :kind
    # A Hash with the other fields of the source, for example its "address" and "role".
    attr_reader :settings
    # The application that uses the secret.
    attr_reader :application

    # Builds the value from the Hash of a result.
    def self.from_projection(fields)
      new(fields.fetch("location"), source: fields.fetch("source"), version: fields["version"],
                                    kind: fields.fetch("kind"), settings: fields.fetch("settings"),
                                    application: fields.fetch("application"))
    end

    def initialize(location, source: "", version: nil, kind: "", settings: {}, application: "")
      @location = location
      @source = source
      @version = version
      @kind = kind
      @settings = settings
      @application = application
      freeze
    end
  end

  # Where an agent gets each secret, and which application can use it. You maintain the map
  # on the agent, usually as TOML. It has no secret value. SecretMap.parse reads it.
  class SecretMap
    # A Hash from the name of each source to its kind.
    attr_reader :sources
    # The names that a token can use without a source.
    attr_reader :names

    # Reads the map of an agent from TOML text, or from a Hash with the same fields.
    def self.parse(source)
      new(Protocol.invoke("secret_map", source))
    end

    def initialize(fields) # :nodoc:
      @fields = fields
      @sources = fields.fetch("sources").transform_values { |source| source.fetch("kind") }.freeze
      @names = fields.fetch("secrets").keys.freeze
    end

    # Finds the source and the location of a SecretToken. Does not connect to the source.
    # Raises SecretError if the map does not permit it.
    def lookup(application, token)
      raise TypeError, "expected a SecretToken, not #{token.class}" unless token.is_a?(SecretToken)

      answer = Protocol.invoke("secret_lookup", { map: @fields, application: application, tokens: [token] }).first
      if (refusal = answer["refusal"])
        raise SecretError.new(refusal.fetch("reason").to_sym, refusal.fetch("message"))
      end

      SecretLookup.from_projection(answer.fetch("lookup"))
    end

    def to_h
      @fields
    end

    def to_json(*arguments)
      @fields.to_json(*arguments)
    end

    def inspect
      "#<BigIP::SecretMap sources=#{sources.keys} names=#{names}>"
    end
  end

  # The value of one secret. +inspect+ and +to_s+ do not show it, and JSON, YAML and
  # Marshal refuse it.
  class SecretValue
    # A String with one of these encodings has bytes, or has the bytes of UTF-8 text.
    BYTES = [Encoding::UTF_8, Encoding::US_ASCII, Encoding::BINARY].freeze
    private_constant :BYTES

    def initialize(value)
      raise TypeError, "a secret is a String, not #{value.class}" unless value.is_a?(String)

      @data = copy(BYTES.include?(value.encoding) ? value : value.encode(Encoding::UTF_8))
    end

    # Returns a copy of the secret as UTF-8 text. Ruby does not overwrite the copy, so do
    # not keep it.
    def reveal
      copy(@data)
    end

    def bytesize
      @data.bytesize
    end

    # Overwrites the value. A driver does this after the request, and SecretAgent#get with
    # a block does this at the end of the block. The String that the resolver returned can
    # stay in memory until Ruby uses that memory again.
    def clear
      @data.bytesize.times { |index| @data.setbyte(index, 0) }
      @data.clear
      nil
    end

    def to_s
      "#<BigIP::SecretValue hidden>"
    end
    alias inspect to_s

    def to_json(*)
      raise TypeError, "a SecretValue cannot be saved"
    end
    alias marshal_dump to_json
    alias encode_with to_json

    private

    # String#dup shares the memory of a long text, and +clear+ cannot overwrite shared memory.
    def copy(text)
      (String.new(capacity: text.bytesize) << text).force_encoding(Encoding::UTF_8)
    end
  end

  # Gets secrets from the environment variables of the program.
  #
  # The secret "checkout-probe" is in CHECKOUT_PROBE, and "kv/shop/api#key" is in
  # KV_SHOP_API_KEY. The prefix, for example "BIGIP_", goes in front of each name. Use one
  # if a person that you do not trust can write the tokens.
  #
  # Each resolver of the library has the method +resolve+, which gets a SecretLookup and
  # returns the value or nil. For your own store, write a class with that method:
  #
  #   class VaultSecretResolver
  #     def initialize(client)
  #       @client = client # a Vault::Client from the gem vault
  #     end
  #
  #     def resolve(lookup)
  #       path, field = lookup.location.split("#", 2)
  #       mount, path = path.split("/", 2)
  #       @client.kv(mount).read(path, lookup.version)&.data&.fetch(field.to_sym, nil)
  #     end
  #   end
  #
  # An exception says that the store cannot answer. A Proc or a Method that gets the lookup is
  # also a resolver. The call can block, so give it a timeout.
  class EnvSecretResolver
    def initialize(prefix: "")
      @prefix = prefix
    end

    def resolve(lookup)
      LocalSecret.refuse_version(lookup)
      ENV[LocalSecret.variable(@prefix, lookup.location)]
    end
  end

  # Gets secrets from a .env file. The names are the same as for EnvSecretResolver.
  #
  # This reads the file for each secret. Make sure that only your account can read it.
  #
  # A line is <tt>NAME=value</tt>, also after +export+. A <tt>#</tt> starts a comment at the
  # start of a line or after a space. Text in <tt>'</tt> is used as it is. Text in
  # <tt>"</tt> can have <tt>\n</tt>, <tt>\r</tt>, <tt>\t</tt>, <tt>\"</tt>, <tt>\\\\</tt> and
  # <tt>\$</tt>. A <tt>$</tt> has no special meaning, and a value is always on one line. The
  # last line with a name wins.
  class DotEnvSecretResolver
    ESCAPES = { "n" => "\n", "r" => "\r", "t" => "\t", '"' => '"', "\\" => "\\", "$" => "$" }.freeze
    private_constant :ESCAPES

    def initialize(path = ".env", prefix: "")
      @path = path
      @prefix = prefix
    end

    def resolve(lookup)
      LocalSecret.refuse_version(lookup)
      LocalSecret.find(@path, LocalSecret.variable(@prefix, lookup.location)) do |line|
        name, equals, text = line.delete_prefix("export ").partition("=")
        [name.rstrip, value(text.strip)] unless equals.empty?
      end
    end

    private

    def value(text)
      case text[0]
      when "'" then text[/\A'([^']*)'\s*(?:#.*)?\z/, 1]
      when '"'
        text[/\A"((?:[^"\\]|\\.)*)"\s*(?:#.*)?\z/, 1]&.gsub(/\\(.)/) { |escape| ESCAPES.fetch(escape[1], escape) }
      else text.sub(/(?:\A|\s)#.*/, "").rstrip
      end
    end
  end

  # Gets secrets from a file with one <tt>name=value</tt> on each line.
  #
  # The name is the exact text of the token, for example "checkout-probe" or
  # "kv/shop/api#key". The value is all the text after the first <tt>=</tt>, without the
  # spaces at its start and end. Quotes have no special meaning. An empty line and a line
  # that starts with <tt>#</tt> have no effect. The last line with a name wins.
  #
  # This reads the file for each secret. Make sure that only your account can read it.
  class KeyValueSecretResolver
    def initialize(path)
      @path = path
    end

    def resolve(lookup)
      LocalSecret.refuse_version(lookup)
      LocalSecret.find(@path, lookup.location) do |line|
        name, equals, value = line.partition("=")
        [name.rstrip, value.strip] unless equals.empty?
      end
    end
  end

  # Gets secrets from the arguments of the program, which are ARGV by default.
  #
  # The argument is <tt>--secret NAME=VALUE</tt> or <tt>--secret=NAME=VALUE</tt>. The name is
  # the exact text of the token. The last argument with a name wins, and <tt>--</tt> ends the
  # arguments that this reads. An argument that is not correct raises ArgumentError.
  #
  # Other users of the computer can see the arguments of a program, and a shell can keep
  # them in its history. Use this for a test, and a file or a store for other work.
  class ArgumentSecretResolver
    def initialize(arguments = ARGV)
      @secrets = {}
      rest = arguments.take_while { |argument| argument != "--" }
      while (argument = rest.shift)
        next unless argument == "--secret" || argument.start_with?("--secret=")

        pair = argument == "--secret" ? rest.shift.to_s : argument.delete_prefix("--secret=")
        name, equals, value = pair.partition("=")
        if name.empty? || equals.empty?
          raise ArgumentError, "an argument after --secret must have the form NAME=VALUE"
        end

        @secrets[name] = SecretValue.new(value)
      end
    end

    def resolve(lookup)
      LocalSecret.refuse_version(lookup)
      @secrets[lookup.location]&.reveal
    end
  end

  # Asks other resolvers in order, and returns the first value.
  #
  # It asks the next resolver only if one does not have the secret. A resolver that fails
  # stops the search, because the next one can have an old value.
  class ChainSecretResolver
    def initialize(*resolvers)
      @resolvers = resolvers.freeze
    end

    def resolve(lookup)
      @resolvers.each do |resolver|
        found = SecretRequest.call(resolver, lookup)
        return found unless found.nil?
      end
      nil
    end

    # Omits the resolvers, because one of them can contain a credential.
    def inspect
      "#<#{self.class} resolvers=#{@resolvers.size}>"
    end
  end

  # A SecretMap with a resolver for each kind of source.
  #
  # Use it in an agent that serves the plans of more than one application. The map gives a
  # name to each secret, and says which application can use it. Then give the driver the
  # resolver for one application:
  #
  #   map = BigIP::SecretMap.parse(File.read("agent.toml"))
  #   agent = BigIP::SecretAgent.new(map, "vault" => VaultSecretResolver.new(vault))
  #   agent.check("shop", BigIP::SecretToken.new("checkout-probe")) # before the first write
  #   providers = BigIP::Providers.journal(journal, secrets: agent.for_application("shop"))
  class SecretAgent
    attr_reader :map

    # The resolvers are a Hash from the kind of a source to its resolver.
    def initialize(map, resolvers)
      @map = map
      @resolvers = resolvers.transform_keys(&:to_s)
    end

    # Returns the resolver for the driver that writes for one application. If the resolver of
    # the source does not have the secret, this one returns nil, so that a chain asks the next
    # resolver. Each other SecretError stops the chain.
    def for_application(application)
      lambda do |lookup|
        source = lookup.source unless lookup.source.empty?
        get(application, SecretToken.new(lookup.location, source: source, version: lookup.version))
      rescue SecretError => error
        raise unless error.reason == :not_found
      end
    end

    # Makes sure that the agent can supply a secret now. Raises SecretError if not. This
    # gets the value and discards it, because only a read shows that the source gives it.
    def check(application, token)
      get(application, token).clear
    end

    # Gets a SecretValue. A driver with a resolver from +for_application+ calls this itself.
    # With a block, it clears the value at the end and returns the result of the block.
    # Raises SecretError.
    def get(application, token)
      lookup = map.lookup(application, token)
      resolver = @resolvers.fetch(lookup.kind) do
        raise SecretError.new(:no_resolver, "#{token} needs a secret resolver for the kind #{lookup.kind}")
      end
      value = SecretRequest.ask(resolver, lookup, token)
      return value unless block_given?

      begin
        yield value
      ensure
        value.clear
      end
    end

    # Omits the resolvers, because one of them can contain a credential.
    def inspect
      "#<#{self.class} map=#{map.inspect} kinds=#{@resolvers.keys}>"
    end
  end

  module SecretRequest # :nodoc:
    # Gets the SecretValue of a token for a driver.
    def self.resolve(resolver, token)
      raise SecretError.new(:no_resolver, "#{token} needs providers with a secret resolver") if resolver.nil?

      ask(resolver, SecretLookup.new(token.secret, source: token.source.to_s, version: token.version), token)
    end

    def self.ask(resolver, lookup, token)
      begin
        found = call(resolver, lookup)
        value = found.nil? || found.is_a?(SecretValue) ? found : SecretValue.new(found)
      rescue SecretError
        # An agent is also a resolver, and its error already has a reason.
        raise
      rescue StandardError
        raise SecretError.new(:resolver_failed, "the secret resolver failed for #{token}")
      end
      raise SecretError.new(:not_found, "the secret resolver does not have #{token}") if value.nil?

      text = value.reveal
      return value unless text.empty? || !text.valid_encoding? || text.start_with?("$M$")

      value.clear
      raise SecretError.new(:invalid_value, "the value for #{token} is empty, is not text or starts with $M$")
    end

    def self.call(resolver, lookup)
      resolver.respond_to?(:resolve) ? resolver.resolve(lookup) : resolver.call(lookup)
    end
  end
  private_constant :SecretRequest

  # What the resolvers for the environment, files and arguments have in common.
  module LocalSecret # :nodoc:
    # To ignore the version would write a different value without a message.
    def self.refuse_version(lookup)
      raise ArgumentError, "this resolver has no versions" if lookup.version
    end

    def self.variable(prefix, location)
      prefix + location.gsub(/[^A-Za-z0-9]/, "_").upcase
    end

    # Returns the last value for a name. The block returns the name and the value of a
    # line. Each line must be correct.
    def self.find(path, wanted)
      found = nil
      File.foreach(path, encoding: Encoding::UTF_8).with_index(1) do |line, number|
        raise ArgumentError, "line #{number} is not UTF-8 text" unless line.valid_encoding?

        line = line.strip
        next if line.empty? || line.start_with?("#")

        name, value = yield line
        raise ArgumentError, "line #{number} is not a name, = and a value" if value.nil? || name.empty?

        found = value if name == wanted
      end
      found
    end
  end
  private_constant :LocalSecret
end
