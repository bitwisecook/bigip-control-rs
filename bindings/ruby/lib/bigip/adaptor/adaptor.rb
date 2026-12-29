# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "native"
require_relative "../transport/connection"
require_relative "../driver/drivers"
require_relative "providers"
require_relative "device"
require_relative "association"
require_relative "key"
require_relative "../model/kinds"
require_relative "view"
require_relative "tls_rollout"
require_relative "claim"
require_relative "preview"
require_relative "transaction"
require_relative "run"
require_relative "as3"
require_relative "onboarding"
require_relative "fixture"

module BigIP
  # Use Adaptor.open to register one driver for each named
  # {authority}[link:../python-api/glossary.html#term-Authority]. Use ListDriver
  # to compose routes and CachedDriver to keep eligible observations.
  # Adaptor#device selects the authority without a read. Device#load reads fresh
  # through its registered driver. A Device retains the adaptor and its native state.
  #
  # A blocking SDK call waits on the caller thread. Other Ruby threads can run
  # while it waits. Exchange, secret resolver and credential callbacks run in Ruby
  # threads managed by the binding. A +timeout:+ is in seconds. If the wait ends
  # after admission, the run can still finish.
  #
  # {Find the admitted run after a wait ends}[link:../bindings/ruby/docs/checked-execution.html#find-the-admitted-run-after-a-wait-ends]
  #
  # == Select an authority and inspect its run
  #
  # An {estate}[link:../docs/design/estate-definition.html#use-one-estate-definition-across-planning-and-reporting]
  # describes placement across authorities. Open this adaptor with a driver for
  # each authority you need. Use #device to select one authority.
  # {BigIP::Estate.preview}[rdoc-ref:BigIP::Estate.preview] reads the estate's
  # declared authorities. BigIP::EstateFixture rehearses an estate from saved inputs.
  #
  # * {BigIP::Adaptor::Device}[rdoc-ref:BigIP::Device] selects a source.
  #   Its key identifies one object as a {BigIP::Adaptor::Key}[rdoc-ref:BigIP::Key].
  # * {BigIP::Adaptor::ConnectedEstate}[rdoc-ref:BigIP::ConnectedEstate] scopes
  #   workload association lookups across the registered authorities.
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
    # BigIP::ConnectedEstate returned by #estate.
    ConnectedEstate = BigIP::ConnectedEstate

    # BigIP::Device returned by #device.
    Device = BigIP::Device
    # Selector for Device#persistence_count.
    PersistenceQuery = BigIP::PersistenceQuery

    # Evidence returned by Device#persistence_count.
    PersistenceCount = BigIP::PersistenceCount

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

    # Opens an adaptor with one driver per authority. Use ListDriver for a
    # composition or CachedDriver for a cache. A legacy Array uses the same
    # ordered rule. Without providers, the journal is in memory.
    # Two keys with the same authority raise InvalidError
    # (+bigip.adaptor.duplicate+). A missing native module raises LoadError.
    def self.open(drivers, providers: nil)
      unless drivers.is_a?(Hash)
        raise TypeError, "the drivers are a Hash from each authority to a driver or an Array of drivers"
      end
      unless providers.nil? || providers.is_a?(Providers)
        raise TypeError, "expected BigIP::Providers, not #{providers.class}"
      end

      AdaptorNative.load_native
      entries = DriverSpec.entries(drivers) do |value, name|
        driver = value
        if value.is_a?(Array)
          raise ArgumentError, "give #{name} a driver" if value.empty?

          driver = ListDriver.new(value, rule: :ordered)
        end
        DriverSpec.adaptor(driver)
      end
      native_open(entries, providers&.to_native)
    end

    # Returns a {BigIP::Adaptor::Device}[rdoc-ref:BigIP::Device] without reading the source.
    # An unknown authority raises NotFoundError with code +bigip.adaptor.authority+.
    # Use Error#code to read the stable code.
    def device(authority)
      native_device(authority.to_s)
    end

    # Returns a ConnectedEstate scoped to the registered device authorities.
    # Creating the handle makes no device request.
    def estate
      ConnectedEstate.new { |lookup, resolver, timeout| native_workload_associations(lookup, resolver, timeout) }
    end

    # Looks up one Run by its run ID. It waits for the journal and makes no
    # device request. To reopen it from another process, configure the same
    # durable journal and device authorities. Run#outcome can continue this run.
    #
    # {Recover the original run}[link:../bindings/ruby/docs/checked-execution.html#recover-the-same-run]
    def run(id)
      native_run(id.to_s)
    end

    # Continues unfinished runs across this adaptor's writable devices.
    # This can contact BIG-IP. Returns the resulting RunStatus records.
    # Use Adaptor#run and Run#outcome for one known run.
    def recover
      native_recover
    end

    def inspect
      "#<#{self.class}>"
    end
  end
end
