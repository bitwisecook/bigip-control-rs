# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "native"

module BigIP
  # The status of a run, from the journal.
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

  # A durable run. Adaptor#run finds it from its ID, also in another process.
  class Run
    attr_reader :id

    # The RunStatus. It reads only the journal.
    def status
      native_status
    end

    # Continues the run until it has an Outcome or is in doubt. The limit ends the wait only.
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

  # The outcome of a run.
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

    # A new transaction that restores the values before the run, and its Outcome.
    def revert(timeout: nil)
      native_revert(AdaptorNative.milliseconds(timeout))
    end

    def inspect
      "#<#{self.class} committed=#{committed?} attempt=#{attempt.inspect}>"
    end
  end
end
