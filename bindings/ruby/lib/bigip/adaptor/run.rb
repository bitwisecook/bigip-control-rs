# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "native"

module BigIP
  # A point-in-time record of the run's journal state. Read Run#status again
  # for later attempts or a changed state.
  #
  # {Inspect the recorded run}[link:../bindings/ruby/docs/checked-execution.html#recover-the-same-run]
  class RunStatus
    # The ID of the run.
    attr_reader :id
    # Such as "admitted", "committed", "satisfied" or "in-doubt".
    attr_reader :state
    attr_reader :attempts
    # The Error that says why the run did not commit or is in doubt, or what a
    # revert did not find, or nil.
    attr_reader :cause

    def initialize(id, state, attempts, cause)
      @id = id
      @state = state
      @attempts = attempts
      @cause = cause
      freeze
    end
    private_class_method :new

    def inspect
      "#<#{self.class} #{id} #{state} attempts=#{attempts}>"
    end
  end

  # +BigIP::Adaptor::Run+ identifies a change after admission. Transaction#run
  # gives the run when it is available. Use Adaptor#run to reopen the same record
  # by ID. With a durable journal, another process can reopen it.
  #
  # Run#status reads the journal. Run#outcome can continue the run to a result
  # or an in-doubt state. Use the same ID and journal after a lost reply. In
  # a checked fixture, the result records whether that run committed.
  #
  # == Admission and recovery
  #
  # {rdoc-image:../../docs/guides/execution-flow.svg:A run retains its identity through recovery}[link:../bindings/ruby/docs/checked-execution.html#checked-execution-diagram]
  #
  # {Journal}[link:../python-api/glossary.html#term-Journal] ·
  # {Recover an admitted run}[link:../docs/design/async-calls.html#recovering-an-admitted-run] ·
  # {Ruby checked execution}[link:../bindings/ruby/docs/checked-execution.html]
  #
  # == Reopen the run of one fixture change
  #
  # From the source tree or unpacked manual, use
  # <tt>ruby bindings/ruby/examples/adaptor/checked_pool_edit.rb</tt> with the gem installed.
  #
  # Expect <tt>true committed 5 2</tt>. The code reopens the existing run to read its status.
  #
  # {Download the complete example}[link:../bindings/ruby/examples/adaptor/checked_pool_edit.rb]
  #
  #   :include: adaptor/checked_pool_edit.rb
  class Run
    attr_reader :id

    # Returns a RunStatus snapshot from the journal without contacting BIG-IP.
    #
    # {Read status before resolving the run}[link:../bindings/ruby/docs/checked-execution.html#recover-the-same-run]
    def status
      native_status
    end

    # Returns the recorded Outcome or continues the same unfinished run.
    # This can contact BIG-IP to resolve uncertainty. The outcome can still
    # be in doubt. The +timeout:+ bounds this blocking wait in seconds.
    # If the wait ends, keep this run and use Run#status before waiting again.
    # Use Run#stop to request a safe stop.
    #
    # {Continue the same run in the lost-reply fixture}[link:../bindings/ruby/docs/checked-execution.html#replay-the-fixture-cases]
    def outcome(timeout: nil)
      native_outcome(AdaptorNative.milliseconds(timeout))
    end

    # Asks the core to stop the run at the next safe point. Returns the RunStatus.
    def stop
      native_stop
    end

    def ==(other)
      other.is_a?(Run) && id == other.id
    end
    alias eql? ==

    def hash
      [Run, id].hash
    end

    def inspect
      "#<#{self.class} #{id}>"
    end
  end

  # The result of one Run. Use #committed? and #attempt to distinguish a
  # commit from a check that found the requested values already present.
  # Use #revert to request a separate checked inverse with its own Outcome.
  #
  # == From outcome to checked inverse
  #
  # {rdoc-image:../../docs/guides/execution-flow.svg:An inverse has its own admission}[link:../bindings/ruby/docs/checked-execution.html#checked-execution-diagram]
  #
  # {Ruby outcome guide}[link:../bindings/ruby/docs/adaptor.html#read-an-outcome-and-revert] ·
  # {Recover an admitted run}[link:../docs/design/async-calls.html#recovering-an-admitted-run]
  #
  # == Read back a change and its inverse
  #
  # With the gem installed, use <tt>ruby bindings/ruby/examples/adaptor/checked_pool_edit.rb</tt>.
  # Expect <tt>true committed 5 2</tt>. The final ratio comes from a fresh read
  # after the inverse.
  #
  # {Download the complete example}[link:../bindings/ruby/examples/adaptor/checked_pool_edit.rb]
  #
  #   :include: adaptor/checked_pool_edit.rb
  class Outcome
    # The attempt that committed, or nil.
    attr_reader :attempt

    # True when the run committed. False when the device already had the values.
    def committed?
      @committed
    end

    # The Run of the outcome.
    def run
      native_run
    end

    # Accepts the steps of the revert that have no inverse.
    def accept_irreversible
      native_accept_irreversible
    end

    # Accepts a revert that runs as ordered groups.
    def accept_ordered
      native_accept_ordered
    end

    # Refuses each step of the revert that has no inverse, also after an accept.
    def forbid_irreversible
      native_forbid_irreversible
    end

    # Requests a separate checked transaction to restore the previous values
    # and blocks for its Outcome. A stale baseline or a refused inverse can
    # prevent the restoration.
    def revert(timeout: nil)
      native_revert(AdaptorNative.milliseconds(timeout))
    end

    def inspect
      "#<#{self.class} committed=#{committed?} attempt=#{attempt.inspect}>"
    end
  end
end
