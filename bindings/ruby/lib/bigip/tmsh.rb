# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "error"
require_relative "managed"

module BigIP
  # The device did not confirm a change of a TmshWriter. The message has no value of a secret.
  class TmshError < BindingError
    # How far the change came:
    #
    # ["NotSent"] The device did not get it.
    # ["MaybeDelivered"] The result is not known. Read the objects before you send another
    #                    change.
    # ["Answered"] The device refused it.
    attr_reader :delivery

    def initialize(code, message, delivery)
      super(code, message)
      @delivery = delivery
    end
  end

  # A read of one component through tmsh. Without a name and a pattern, it reads the objects in
  # all folders.
  #
  #   BigIP::TmshQuery.new("ltm pool", name: "/Common/web")
  #   BigIP::TmshQuery.new("ltm pool", action: :show, pattern: "/Common/web*")
  class TmshQuery
    # The component is for example "ltm pool", a module such as "ltm", or "/" for all modules.
    #
    # The action :list reads configuration, and all properties if there are no arguments. The
    # action :show reads the state or the statistics, with exact numbers. The action :help reads
    # the manual page.
    #
    # The name selects one object, and the library refuses a pattern there. The pattern selects
    # the objects with a name that agrees. The folder selects the objects in it and in the
    # folders below it. The arguments are for example names of properties, as in TmshCommand.new.
    # With without_defaults, the output does not have the settings with a default value, as a
    # saved configuration does.
    def initialize(component, action: :list, name: nil, pattern: nil, folder: nil, arguments: [],
                   without_defaults: false)
      @fields = {
        action: action, component: component, name: name&.to_s, pattern: pattern, folder: folder&.to_s,
        arguments: TmshArguments.check(arguments), without_defaults: without_defaults
      }.compact.freeze
      freeze
    end

    # The fields for the bridge.
    def to_h
      @fields
    end
  end

  # A command that can change a device.
  #
  #   BigIP::TmshCommand.new(:modify, "ltm pool", name: "/Common/web",
  #                          arguments: ["members", "add", ["192.0.2.1:80", ["description", "web server 1"]]])
  #   BigIP::TmshCommand.new(:save, "sys config")
  class TmshCommand
    # The verb is :cp, :create, :delete, :generate, :install, :load, :modify, :mv, :publish,
    # :reset_stats, :restart, :revoke, :run, :save, :send_mail, :start, :stop, :uninstall, :reboot
    # or :shutdown. The device decides if a component accepts it. The last two have no component.
    #
    # The name selects one object, and the library refuses a name that can select more than one.
    # The pattern selects each object of one folder with a name that agrees. Without both, a verb
    # such as :reset_stats operates on all the objects.
    #
    # The arguments are what follows the name. A String or a Symbol is one name, option or value,
    # and the library adds the necessary quotes. An Array is a list or a group of settings, which
    # tmsh has in braces. A SecretToken is the place for a secret, after an option such as
    # "password". Only SSH permits it.
    def initialize(verb, component = nil, name: nil, pattern: nil, arguments: [], query: nil, file: nil)
      @fields = {
        verb: verb.to_s.tr("_", "-"), component: component, name: name&.to_s, pattern: pattern,
        arguments: TmshArguments.check(arguments), query: query&.to_h, file: file
      }.compact
      @fields.delete(:arguments) if arguments.empty?
      @fields.freeze
      freeze
    end

    # Returns the command that writes the output of a TmshQuery with the action :show to a new
    # file in /shared on the device. The file is a name without a folder.
    def self.save_to_file(query, file)
      new(:save_to_file, query: query, file: file)
    end

    # The fields for the bridge.
    def to_h
      @fields
    end

    # The SecretToken objects in the arguments.
    def secrets
      @fields.fetch(:arguments, []).flatten.grep(SecretToken)
    end
  end

  module TmshArguments # :nodoc:
    def self.check(arguments)
      raise TypeError, "the arguments must be an Array" unless arguments.is_a?(Array)

      arguments.map do |argument|
        case argument
        when Array then check(argument)
        when String, SecretToken then argument
        when Symbol then argument.to_s
        else raise TypeError, "a tmsh argument cannot be #{argument.class}"
        end
      end.freeze
    end
  end
  private_constant :TmshArguments

  # One object in a TmshOutput.
  class TmshEntry
    # The text before the brace, for example "ltm pool web".
    attr_reader :header
    # The name with its folder, or nil if the object has none.
    attr_reader :name
    # The text in the braces. For an iRule, this is its source.
    attr_reader :body
    # An Array of names and values in their order, as tmsh writes them. A value that is a list or
    # a group has its braces. The source of an iRule has no settings.
    attr_reader :settings

    def initialize(fields)
      @header, @name, @body = fields.values_at("header", "name", "body").map(&:freeze)
      @settings = fields.fetch("settings").each { |pair| pair.each(&:freeze).freeze }.freeze
      freeze
    end

    # The value of the first setting with a name, or nil.
    def [](name)
      pair = settings.assoc(name.to_s)
      pair && pair.last
    end
  end

  # The output of a TmshQuery.
  class TmshOutput
    # The text as tmsh wrote it, without the warnings.
    attr_reader :text
    # The warnings, for example that a component is deprecated.
    attr_reader :warnings
    # The options that the library added and the component accepted. Without "raw", tmsh can
    # round a number.
    attr_reader :options
    # An Array of TmshEntry, or nil if the text is a table or other text.
    attr_reader :entries

    def initialize(fields)
      @text = fields.fetch("text").freeze
      @warnings = fields.fetch("warnings").freeze
      @options = fields.fetch("options").freeze
      @entries = fields["entries"]&.map { |entry| TmshEntry.new(entry) }.freeze
      freeze
    end

    def to_s
      text
    end
  end

  # Changes a device through tmsh. ReadAdaptor#tmsh_writer makes one.
  #
  # Each method sends its change one time. It does not read the objects before or after, and it
  # does not save the configuration. To save it, run TmshCommand.new(:save, "sys config").
  #
  # Each method raises TmshError if the change is not valid or the device did not confirm it, and
  # SecretError if a secret is not available. Then the device did not get the change.
  #
  # The mode :validate finds the errors and changes nothing. The mode :apply makes all the
  # changes or none.
  class TmshWriter
    include HoldsCredentials

    def initialize(client, adaptor, configuration, secrets, limit) # :nodoc:
      @client = client
      @adaptor = adaptor
      @configuration = configuration
      @secrets = secrets
      @limit = Float(limit)
      raise ArgumentError, "the limit must be more than zero seconds" unless @limit.positive? && @limit.finite?
    end

    # Runs one TmshCommand, and returns the text that tmsh wrote.
    def run(command)
      change({ action: "run", command: command.to_h }, [command])
    end

    # Runs TmshCommand objects in one transaction. Each one must create, modify or delete one
    # object.
    def transaction(commands, mode)
      change({ action: "transaction", commands: commands.map(&:to_h), mode: mode }, commands)
      nil
    end

    # Merges configuration text, such as the stanzas of an SCF. This is the way to send an iRule.
    # Do not send a secret over iControl REST: the process list of the device shows the text for
    # a short time.
    def merge(configuration, mode)
      change({ action: "merge", configuration: configuration, mode: mode }, [])
      nil
    end

    # Changes the text of one object, as the +edit+ command of tmsh does. The block gets the text
    # without the default values, and returns the new text. If the text is the same, this sends
    # nothing and returns false. A merge does not remove a member of a list. Another user can
    # change the object between the read and the merge.
    #
    #   writer.edit("ltm pool", "/Common/web", :apply) { |text| text.sub("old", "new") }
    def edit(component, name, mode)
      raise ArgumentError, "an edit needs the name of an object" if name.to_s.empty?

      current = begin
        @adaptor.tmsh(TmshQuery.new(component, name: name, without_defaults: true)).text
      rescue BindingError, SystemCallError, IOError => error
        raise TmshError.new(error.is_a?(BindingError) ? error.code : "driver_error", error.message, "NotSent")
      end
      text = yield current
      return false if text == current

      merge(text, mode)
      true
    end

    # Omits the credentials.
    def inspect
      "#<#{self.class} authority=#{@adaptor.authority.inspect}>"
    end

    private

    def change(change, commands)
      values = []
      secrets = commands.flat_map(&:secrets).uniq.map do |token|
        values << SecretRequest.resolve(@secrets, token)
        { token: token, value: values.last.reveal }
      end
      send_change(driver: @configuration, change: change, limit_seconds: @limit, secrets: secrets)
    ensure
      values&.each(&:clear)
    end

    # Adds the delivery to an error that has none, for example because the bridge stopped.
    def send_change(input)
      @client.invoke("tmsh_change", input).fetch("output")
    rescue TmshError
      raise
    rescue BindingError => error
      raise TmshError.new(error.code, error.message, "NotSent")
    rescue Errno::ENOENT, Errno::EACCES => error
      raise TmshError.new("driver_error", error.message, "NotSent")
    rescue SystemCallError, IOError, JSON::ParserError => error
      raise TmshError.new("driver_error", error.message, "MaybeDelivered")
    end
  end

  class ReadAdaptor
    # Reads any component of tmsh into a TmshOutput. The driver can use SSH or iControl REST, or
    # it can be a CustomRestDriver. Raises ArgumentError if it reads an archive, and BindingError
    # if the TmshQuery is not valid or tmsh refuses it.
    def tmsh(query)
      raise TypeError, "expected a TmshQuery, not #{query.class}" unless query.is_a?(TmshQuery)

      refuse_archive
      TmshOutput.new(@client.invoke("tmsh_read", driver: @configuration, query: query.to_h))
    end

    # Returns a TmshWriter for this device. The limit is the longest time for one change, in
    # seconds. Over iControl REST, a request also has the limit of its connection. Opens no
    # connection. Raises ArgumentError if the driver reads an archive.
    def tmsh_writer(limit: 30)
      refuse_archive
      TmshWriter.new(@client, self, @configuration, @secrets, limit)
    end

    private

    def refuse_archive
      raise ArgumentError, "an archive has no tmsh" if @configuration.fetch(:kind) == "archive"
    end
  end
end
