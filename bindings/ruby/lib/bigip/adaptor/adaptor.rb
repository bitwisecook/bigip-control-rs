# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "native"
require_relative "../transport/connection"
require_relative "../driver/drivers"
require_relative "providers"
require_relative "device"
require_relative "key"
require_relative "../model/kinds"
require_relative "view"
require_relative "claim"
require_relative "preview"
require_relative "transaction"
require_relative "run"
require_relative "fixture"

module BigIP
  # Use Adaptor.open to give each named authority its drivers. Adaptor#device
  # selects an {authority}[link:../python-api/glossary.html#term-Authority]
  # without a read. Device#load reads through the selected driver's connection.
  # A Device keeps a reference to its Adaptor. Ruby releases their native
  # handles when it collects the objects.
  #
  # A call that does I/O waits on the caller thread and releases the GVL. A
  # +timeout:+ is in seconds. If the timeout ends a wait after admission, the
  # run can still finish. For recovery across processes, configure a durable
  # journal with Providers.journal and reopen the run with Adaptor#run.
  # Exchange, resolver and credential callbacks run in Ruby threads managed
  # by the binding.
  #
  # == Select an authority and inspect its run
  #
  # An {estate}[link:../docs/design/estate-definition.html#use-one-estate-definition-across-planning-and-reporting]
  # describes placement across authorities. Open this adaptor with a driver for
  # each authority you need. Use #device to select one authority.
  # BigIP::EstateFixture rehearses an estate from saved inputs.
  #
  # * {BigIP::Adaptor::Device}[rdoc-ref:BigIP::Device] selects a source.
  #   Its key identifies one object as a {BigIP::Adaptor::Key}[rdoc-ref:BigIP::Key].
  # * {BigIP::Adaptor::View}[rdoc-ref:BigIP::View] and
  #   {BigIP::Adaptor::Observation}[rdoc-ref:BigIP::Observation] hold the evidence from a load.
  # * {BigIP::Adaptor::Transaction}[rdoc-ref:BigIP::Transaction],
  #   {BigIP::Adaptor::Preview}[rdoc-ref:BigIP::Preview] and
  #   {BigIP::Adaptor::Prepared}[rdoc-ref:BigIP::Prepared] cover the draft and its checked stages.
  # * {BigIP::Adaptor::Run}[rdoc-ref:BigIP::Run],
  #   {BigIP::Adaptor::RunStatus}[rdoc-ref:BigIP::RunStatus] and
  #   {BigIP::Adaptor::Outcome}[rdoc-ref:BigIP::Outcome] cover admitted execution and recovery.
  #
  # The corresponding constants under BigIP refer to the same classes.
  #
  # == Adaptor and drivers
  #
  # {rdoc-image:../../docs/guides/control-layers.svg:Adaptor, driver and transport}[link:../docs/design/layers.html#control-layer-diagram]
  #
  # {Adaptor architecture}[link:../docs/design/layers.html#the-adaptor] ·
  # {Ruby adaptor guide}[link:../bindings/ruby/docs/adaptor.html]
  #
  # == Open a saved source
  #
  # Use Connection.file and ArchiveDriver.new for the saved SCF. Adaptor.open
  # associates that driver with +snapshot+. Adaptor#device returns its Device.
  # A Device#load in the complete example reads the file and follows the pool link.
  #
  #   source = BigIP::Connection.file("fixtures/archive-objects.scf")
  #   adaptor = BigIP::Adaptor.open({ "snapshot" => BigIP::ArchiveDriver.new(source, format: :scf) })
  #   device = adaptor.device("snapshot")
  #
  # With the gem installed, run the
  # {complete example}[link:../bindings/ruby/examples/adaptor/archive_evidence.rb]
  # from the source tree or unpacked manual. Expect
  # <tt>snapshot present /Tenant/App/backend</tt>. See
  # {Read a saved listener}[link:../bindings/ruby/docs/getting-started.html#read-a-saved-listener-and-tls-association]
  # for the command and fixture.
  class Adaptor
    # BigIP::Device returned by #device.
    Device = BigIP::Device

    # BigIP::Key returned by Device#key.
    Key = BigIP::Key

    # BigIP::View returned by Device#load.
    View = BigIP::View

    # BigIP::Observation in a loaded view.
    Observation = BigIP::Observation

    # BigIP::Transaction returned by Device#transaction.
    Transaction = BigIP::Transaction

    # BigIP::Preview returned by Transaction#preview.
    Preview = BigIP::Preview

    # BigIP::Prepared returned by Transaction#prepare.
    Prepared = BigIP::Prepared

    # BigIP::Run returned by #run or Transaction#submit.
    Run = BigIP::Run

    # BigIP::RunStatus returned by Run#status.
    RunStatus = BigIP::RunStatus

    # BigIP::Outcome returned by Run#outcome or Transaction#commit.
    Outcome = BigIP::Outcome

    # Opens an adaptor. The drivers are a Hash from each authority to a configuration driver,
    # an ArchiveDriver, or an Array of live drivers in order. A configuration read uses the next driver only when
    # the one before it did not send. A write goes through the first driver that carries the whole
    # change. When no driver carries it, it runs as ordered groups, which need
    # Transaction#accept_ordered. A live Array may include TmctlDriver alongside REST and tmsh drivers.
    # Two keys with the same name raise InvalidError,
    # code bigip.adaptor.duplicate. Without providers, the journal is in memory. Raises LoadError
    # if the gem has no native module for this Ruby.
    def self.open(drivers, providers: nil)
      unless drivers.is_a?(Hash)
        raise TypeError, "the drivers are a Hash from each authority to a driver or an Array of drivers"
      end
      unless providers.nil? || providers.is_a?(Providers)
        raise TypeError, "expected BigIP::Providers, not #{providers.class}"
      end

      AdaptorNative.load_native
      seen = {}
      entries = drivers.map do |authority, value|
        name = authority.to_s
        if seen[name]
          raise ErrorRecord.build({ "class" => "invalid", "code" => "bigip.adaptor.duplicate",
                                    "message" => "#{name} has drivers twice" }, nil)
        end

        seen[name] = true
        list = value.is_a?(Array) ? value : [value]
        raise ArgumentError, "give #{name} a driver" if list.empty?

        [name, list.map { |driver| native_driver(driver) }]
      end
      native_open(entries, providers&.to_native)
    end

    def self.native_driver(driver)
      case driver
      when RestDriver, TmshDriver, TmctlDriver, ArchiveDriver then driver.to_native
      when TmuiDriver
        raise TypeError, "a TmuiDriver goes to the tmui: option of RestDriver or TmshDriver"
      else
        raise TypeError, "an authority takes a RestDriver, TmshDriver, TmctlDriver, ArchiveDriver or an Array of them, " \
                         "not #{driver.class}"
      end
    end
    private_class_method :native_driver

    # Returns a {BigIP::Adaptor::Device}[rdoc-ref:BigIP::Device] without reading the source.
    # An unknown authority raises NotFoundError with code +bigip.adaptor.authority+.
    # Use Error#code to read the stable code.
    def device(authority)
      native_device(authority.to_s)
    end

    # Finds an existing Run by its ID. To reopen a run from another process,
    # configure the same durable journal and device authorities.
    #
    # {Recover the original run}[link:../bindings/ruby/docs/checked-execution.html#recover-the-same-run]
    def run(id)
      native_run(id.to_s)
    end

    # Continues each run of the journal that has no final outcome. Returns each RunStatus.
    def recover
      native_recover
    end

    def inspect
      "#<#{self.class}>"
    end
  end
end
