# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"
require "monitor"
require_relative "../envelope"
require_relative "../adaptor/native"
require_relative "../model/kinds"

module BigIP
  # The documents of the engines that extend BIG-IP. Each engine has a module, such as
  # BigIP::Document::As3, with a class for each block. Ruby builds the classes at the first use of the
  # module. sig/bigip/document has the signatures.
  #
  #   as3 = BigIP::Document::As3
  #   declaration = as3.parse(File.read("declaration.json"))
  #   declaration.findings.each { |finding| warn finding }
  #   declaration.all(as3::ServiceHttps).each do |service|
  #     puts service.pool.load_balancing_mode    # :least_connections_member
  #     puts service.server_tls.certificates.first.certificate.node.path
  #   end
  #
  # A property that is not there gives its default, or nil. A link gives its object: a block, or a
  # DeviceLink. A word is a Symbol, and a word that this version does not know is a String. A read
  # raises an InvalidError for a value of a wrong type, and a NotFoundError for a link that leads to
  # nothing. No I/O, and nothing here changes a document.
  module Document
    autoload :As3, "#{__dir__}/as3"
    autoload :DeclarativeApi, "#{__dir__}/declarative_api"
    autoload :Onboarding, "#{__dir__}/onboarding"
    autoload :Fast, "#{__dir__}/fast"
    autoload :Iapps, "#{__dir__}/iapps"
    autoload :IappsLx, "#{__dir__}/iapps_lx"

    # What does not follow the types. It never has a value of the document. It is frozen.
    class Finding
      # The JSON pointer of the value. It has * in the place of a name that is a secret.
      attr_reader :path
      # :error is a wrong type. :warning can be correct for another version of the engine.
      attr_reader :level
      # Such as "type", "unknown_property", "missing" or "limit".
      attr_reader :rule
      # The types that the value can have, for the rule "type".
      attr_reader :expected
      # The property, for the rules "missing" and "unknown_class", or nil.
      attr_reader :property

      def initialize(fields) # :nodoc:
        @path = fields.fetch("path").freeze
        @level = fields.fetch("level").to_sym
        @rule = fields.fetch("rule").freeze
        @text = fields.fetch("text").freeze
        @expected = fields.fetch("expected", []).freeze
        @property = fields["property"].freeze
        freeze
      end

      # The finding as a sentence.
      def to_s
        @text
      end

      def inspect
        "#<#{self.class} #{self}>"
      end
    end

    # A link that leads to a block: the nearest block that has the link, and the JSON pointer of the
    # link, such as "/web/app/service/pool".
    User = Struct.new(:object, :path)

    # The place of a block in its document. A block has it as +node+, so that the block can have a
    # property of any name.
    class Node
      def initialize(source, block) # :nodoc:
        @source = source
        @block = block
        freeze
      end

      # The JSON pointer of the block, such as "/web/app/pool".
      def path
        @block.fetch("path")
      end

      # The name that the document gives to the block, such as "pool".
      def name
        Document.step(path.rpartition("/").last)
      end

      # The class of the engine, such as "Monitor:http", or nil if the types do not have it.
      def type
        @block["class"]
      end

      # The block that has this one, or nil for the whole document.
      def parent
        @block["parent"] && @source.object(@block["parent"])
      end

      # Each link of the document that leads to the block, as Users.
      def used_by
        @block.fetch("used_by", []).map { |user| User.new(@source.object(user["object"]), user["path"]).freeze }.freeze
      end

      # Whether the document gives the property, by its name in the document. If not, a read gives the
      # default or nil.
      def given?(property)
        @block.fetch("given").include?(property)
      end

      # The names in the document that the class does not have.
      def unknown_properties
        @block.fetch("unknown", [])
      end

      # The JSON of the block as a Hash, with its secrets.
      def to_h
        @source.json_at(path)
      end

      # The path. It has * in the place of a name that is a secret.
      def to_s
        shown = @block.fetch("shown", path)
        shown.empty? ? "the document" : shown
      end

      def inspect
        "#<#{self.class} #{self}>"
      end

      attr_reader :source, :block # :nodoc:
    end

    # A block of a document. Document.parse gives it. It is frozen.
    class Block
      # For each property with a set of words, the word of the engine by its symbol.
      WORDS = {}.freeze

      # The words that this version knows for a property: a Hash from each symbol to the word of the
      # engine.
      def self.words(property)
        self::WORDS.fetch(property.to_sym) { raise ArgumentError, "#{self} has no words for #{property}" }
      end

      # The Node: the path, the JSON and the users of the block.
      attr_reader :node

      def initialize(node) # :nodoc:
        @node = node
        freeze
      end
      private_class_method :new

      # It shows no value of the document.
      def inspect
        "#<#{self.class} #{node}>"
      end
    end

    # A block whose class the types do not have. Its node has the JSON.
    class UnknownBlock < Block
    end

    # An object of a device that a document names with its path. It is frozen.
    class DeviceLink
      # The full path, such as "/Common/http", or the ID of an object that has no path.
      attr_reader :path
      # The kinds that the object can have. "ltm/monitor/*" is each monitor. It is empty if the types
      # do not say.
      attr_reader :kinds
      # The address in the REST service, if the document names the object with one, or nil.
      attr_reader :address

      def initialize(path, kinds = [], address = nil)
        @path = path
        @kinds = kinds
        @address = address
        freeze
      end

      # The object in a View of the device. Raises NotLoadedError if the load did not read a kind that
      # the object can have, and NotFoundError if the device does not have the object.
      def find(view)
        Model::Kinds.object(view, view.native_handle.named(kinds, path))
      end

      def ==(other)
        other.is_a?(DeviceLink) && [path, kinds, address] == [other.path, other.kinds, other.address]
      end
      alias eql? ==

      def hash
        [DeviceLink, path, kinds, address].hash
      end

      def to_s
        path
      end

      def inspect
        "#<#{self.class} #{path}>"
      end
    end

    # The objects of a block, as a Hash from the name that the document gives.
    class Objects
      include Enumerable

      def initialize(objects) # :nodoc:
        @objects = objects.freeze
        freeze
      end

      # The objects of one class, such as <tt>tenant.objects.of(as3::Application)</tt>.
      def of(type)
        Objects.new(@objects.select { |_, object| object.is_a?(type) })
      end

      # Gives each name with its object.
      def each(&block)
        return to_enum(:each) { size } unless block

        @objects.each_pair(&block)
        self
      end

      # The object with a name, or nil.
      def [](name)
        @objects[name]
      end

      # As #[]. A name that the block does not have raises a KeyError, or gives the value of the block.
      def fetch(name, &block)
        @objects.fetch(name, &block)
      end

      def names
        @objects.keys
      end

      def values
        @objects.values
      end

      def size
        @objects.size
      end

      def empty?
        @objects.empty?
      end

      def inspect
        "#<#{self.class} #{names.join(', ')}>"
      end
    end

    # A document, with its objects, its links and its check.
    class Declaration
      def initialize(source) # :nodoc:
        @source = source
        freeze
      end
      private_class_method :new

      # The engine, such as "as3".
      def engine
        @source.engine
      end

      # The version of the engine that the types are from.
      def version
        @source.version
      end

      # What does not follow the types, as Findings.
      def findings
        @source.findings
      end

      # The block of the whole document, or an Array of them.
      def root
        @source.value(@source.root)
      end

      # Each block of one class, at any depth.
      def all(type)
        @source.blocks.keys.map { |path| @source.object(path) }.select { |object| object.is_a?(type) }
      end

      # The block at a JSON pointer, such as "/web/app/pool", or nil.
      def at(pointer)
        unless pointer.empty? || pointer.start_with?("/")
          raise ArgumentError, "a JSON pointer starts with /"
        end

        @source.object(pointer) if @source.blocks.key?(pointer)
      end

      # The JSON of the document, with its secrets.
      def to_json(*)
        @source.text.dup
      end

      # It shows no value of the document.
      def inspect
        "#<#{self.class} #{engine} #{version}: #{@source.blocks.size} blocks>"
      end
    end

    # The parsed document, with the answer of the library.
    class Source # :nodoc:
      attr_reader :engine, :text, :version, :root, :findings, :blocks

      def initialize(engine, classes, text, document, type)
        input = { engine: engine, objects: true, document: document }
        input[:class] = type if type
        reply = Protocol.invoke("document_read", input)
        @engine = engine
        @classes = classes
        @text = text
        @whole = type.nil?
        @version = reply.fetch("version").freeze
        @root = reply.fetch("root")
        @findings = reply.fetch("findings").map { |finding| Finding.new(finding) }.freeze
        @blocks = reply.fetch("objects").each_with_object({}) do |block, blocks|
          block["values"] = block.fetch("values").to_h
          blocks[block.fetch("path")] = AdaptorNative.deep_freeze(block)
        end.freeze
        @objects = {}
        @lock = Monitor.new
      end

      # The same path always gives the same object.
      def object(path)
        @lock.synchronize do
          @objects[path] ||= begin
            block = @blocks.fetch(path)
            (@classes[block["class"]] || UnknownBlock).__send__(:new, Node.new(self, block))
          end
        end
      end

      def json_at(path)
        path.split("/", -1).drop(1).inject(JSON.parse(@text)) do |value, step|
          name = Document.step(step)
          value.is_a?(Array) ? value.fetch(Integer(name, 10)) : value.fetch(name)
        end
      end

      def view
        raise Model::Kinds.error("bigip.call.argument", "a block has native objects only in its whole document") unless @whole

        @lock.synchronize { @view ||= View.__send__(:new, *AdaptorNative.document_view(@engine, @text)) }
      end

      # The native object of a block at a place, or nil after the last one.
      def native(block, index)
        key = view.native_handle.document_object(block.fetch("native", block.fetch("path")), index)
        key && Model::Kinds.object(view, key)
      end

      # A value in its own type. The words are those of its property.
      def value(value, words = {})
        case value
        when String then words.fetch(value, value)
        when Array then value.map { |one| value(one, words) }.freeze
        when Hash then form(value, words)
        else value
        end
      end

      private

      def form(value, words)
        case value.fetch("is")
        when "object" then object(value.fetch("path"))
        when "link" then value(value.fetch("to"))
        when "device" then DeviceLink.new(value.fetch("path"), value.fetch("kinds"), value["address"])
        when "address" then Network.parse(value.fetch("text"))
        when "time" then Time.at(value.fetch("seconds"), value.fetch("nanoseconds"), :nsec).utc
        when "secret" then value(value.fetch("value"), words)
        when "map" then value.fetch("entries").map { |name, one| [name, value(one, words)] }.to_h.freeze
        when "json" then value.fetch("value")
        when "error" then raise failure(value)
        end
      end

      def failure(value)
        code, type = { "type" => ["bigip.document.type", "invalid"],
                       "missing" => ["bigip.document.missing", "invalid"],
                       "no_object" => ["bigip.document.no-object", "not-found"] }.fetch(value.fetch("error"))
        Model::Kinds.error(code, value.fetch("text"), type)
      end
    end
    private_constant :Source

    class << self
      # The name of one step of a JSON pointer.
      def step(text) # :nodoc:
        text.gsub("~1", "/").gsub("~0", "~")
      end

      # Builds the classes of the documents of one engine into a module. The generated files call it.
      def build(namespace, engine) # :nodoc:
        AdaptorNative.load_native
        classes = {}
        JSON.parse(AdaptorNative.document_module(engine)).fetch("classes").each do |described|
          above = described["above"] ? classes.fetch(described["above"]) : Block
          type = Class.new(above)
          words = above::WORDS.dup
          described.fetch("members").each do |member|
            own = member.fetch("words").zip(member.fetch("word_names").map { |word| word.downcase.to_sym }).to_h.freeze
            words[member.fetch("name").to_sym] = own.invert.freeze unless own.empty?
            add_property(type, member, own)
          end
          type.const_set(:WORDS, words.freeze)
          add_others(type, described["others"])
          described.fetch("native").each { |name| add_native(type, name) }
          classes[described.fetch("id")] = namespace.const_set(described.fetch("class"), type)
        end
        ids = classes.invert.freeze
        namespace.define_singleton_method(:parse) do |document, type = nil|
          Document.__send__(:read, engine, classes, ids, document, type)
        end
        namespace
      end

      private

      def add_property(type, member, words)
        id = member.fetch("id").freeze
        type.__send__(:define_method, member.fetch("name")) do
          node.source.value(node.block.fetch("values")[id], words)
        end
      end

      def add_others(type, others)
        return unless others

        type.__send__(:define_method, others) do
          found = node.block.fetch("others", []).map { |name, value| [name, node.source.value(value)] }.to_h
          others == "objects" ? Objects.new(found) : found.freeze
        end
      end

      def add_native(type, name)
        type.__send__(:define_method, name) do
          case name
          when "view" then node.source.view
          when "object" then node.source.native(node.block, 0)
          else
            found = []
            while (object = node.source.native(node.block, found.size))
              found << object
            end
            found.freeze
          end
        end
      end

      def read(engine, classes, ids, document, type)
        id = type && ids.fetch(type) { raise TypeError, "#{type.inspect} is not a class of the documents of #{engine}" }
        text = document.is_a?(String) ? document.dup.freeze : JSON.generate(document).freeze
        value = parsed(text)
        # The library selects the variant from the words of the block.
        found = Declaration.__send__(:new, Source.new(engine, classes, text, value, id&.split(":", 2)&.first))
        return found if type.nil? || found.root.is_a?(type)

        raise Model::Kinds.error("bigip.document.type", "the document is not a #{type}")
      end

      # The error of the parser can have a part of the document.
      def parsed(text)
        JSON.parse(text)
      rescue JSON::ParserError
        raise Model::Kinds.error("bigip.call.argument", "the document is not JSON"), cause: nil
      end
    end
  end
end
