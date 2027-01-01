# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"
require_relative "native"

module BigIP
  # A value that another resource gives later, for Transaction#add and Transaction#converge.
  # Qualify refuses the transaction until a later edit gives the value.
  class Pending
    attr_reader :source

    def initialize(source)
      raise TypeError, "the source is a String" unless source.is_a?(String)

      @source = source.dup.freeze
      freeze
    end

    def ==(other)
      other.is_a?(Pending) && source == other.source
    end
    alias eql? ==

    def hash
      [Pending, source].hash
    end
  end

  # +BigIP::Adaptor::Transaction+ holds a draft for one device and its journal.
  # Create it with Device#transaction and add local edits with Transaction#set
  # or Transaction#edit.
  # Call Transaction#load to read the baseline. Transaction#preview uses that
  # evidence and the edits to describe the change and blockers.
  #
  # Transaction#submit qualifies and waits for admission. Transaction#commit
  # also waits for the outcome. Both calls block the caller while other Ruby
  # threads can run. Set +timeout:+ in seconds to limit a wait.
  #
  # If a wait ends before admission, the request can stop without a write.
  # After admission, retain the original Run. Use Transaction#run to look it up.
  # If the handle is still missing, keep the request ID and journal. Wait for
  # admission to settle before replacing the request.
  #
  # == Draft, preview and execution
  #
  # {rdoc-image:../../docs/guides/execution-flow.svg:An admitted attempt stays in the run record}[link:../bindings/ruby/docs/checked-execution.html#checked-execution-diagram]
  #
  # {Preview}[link:../python-api/glossary.html#term-Preview] ·
  # {Run admission and caller waits}[link:../docs/design/async-calls.html#run-admission-and-caller-waits] ·
  # {Ruby checked execution}[link:../bindings/ruby/docs/checked-execution.html]
  #
  # == Preview, commit and revert a fixture member change
  #
  # From the source tree or unpacked manual, use
  # <tt>ruby bindings/ruby/examples/adaptor/checked_pool_edit.rb</tt> with the gem installed.
  #
  # Expect <tt>true committed 5 2</tt>. The fixture ratio stays at 2 during preview, changes to 5 at commit, and returns to 2 on revert.
  #
  # {Download the complete example}[link:../bindings/ruby/examples/adaptor/checked_pool_edit.rb]
  #
  #   :include: adaptor/checked_pool_edit.rb
  class Transaction
    attr_reader :request_id

    # The Run, from admission, or nil before it.
    def run
      native_run
    end

    # Changes one object with the methods of its class. It gives the edit to the block, and returns
    # the transaction. Without a block, it returns the edit.
    #
    #   tx.edit(pool) { |edit| edit.members["web1:80"].ratio = 5 }
    def edit(target)
      edit = target.is_a?(Model::KindObject) ? target._edit(self) : edit_of(target)
      return edit unless block_given?

      yield edit
      self
    end

    # Sets a field by its catalogue name. The path names the field, such as ["members", "/Common/web1:80", "ratio"]. The
    # value is a String, an Integer, true, false or an Array of them. Clear gives a field its
    # default.
    def set(key, path, value)
      raise ArgumentError, "nil is not a value: clear gives the field its default" if value.nil?

      native_set(Model::Kinds.key_of(key), path, value)
    end

    # Gives a field back its default.
    def clear(key, path)
      native_clear(Model::Kinds.key_of(key), path)
    end

    # A value that another resource gives later.
    def pending(key, path, source)
      native_pending(Model::Kinds.key_of(key), path, source)
    end

    # Creates an object. The block sets its fields, as with #edit. Or give a Hash from each
    # catalogue name to a value or a Pending.
    #
    #   tx.add(BigIP::Model::Ltm::Pool.ref("/Common/new")) { |pool| pool.description = "new" }
    def add(key, fields = {}, &block)
      key = Model::Kinds.key_of(key)
      native_add(key, fields)
      block ? edit(key, &block) : self
    end

    # Deletes an object.
    def delete(key)
      native_delete(Model::Kinds.key_of(key))
    end

    # Sets how the change of an owner that traffic uses, a WAF policy or an access profile, goes
    # into effect: "copy" or "in-place". With "in-place" the store and the apply run before the
    # switch, and Preview#in_place lists the owner. Another mode raises an InvalidError.
    def activation(key, mode)
      native_activation(Model::Kinds.key_of(key), mode)
    end

    ##
    # :method: follow_copies
    # Lets an edit of an original change the copy that a switch put in its place. Without it, such a
    # change is the blocker "bigip.copy.superseded". #load gives the edits the names of the copy, and
    # the preview has the warning "bigip.copy.followed". It does no I/O and returns the transaction.

    # Makes each managed field have its desired value: a value, a Pending, or nil for a null. A
    # managed field with no desired value is cleared. Without +managed+, the transaction manages
    # exactly the fields given.
    def converge(key, desired, managed: nil)
      native_converge(Model::Kinds.key_of(key), desired, managed)
    end

    # Sets a field for a secret to a SecretToken. Only the driver gets the value, from the
    # resolver of the providers, just before the send, and only through a driver that verifies
    # the device.
    def secret(key, path, token)
      native_secret(Model::Kinds.key_of(key), path, token)
    end

    # The stored form of the preview, as a frozen Hash with no secret. Device#restore takes it.
    def stored
      AdaptorNative.deep_freeze(JSON.parse(native_stored))
    end

    # Reads the baseline of each object that the edits name.
    def load(timeout: nil)
      native_load(AdaptorNative.milliseconds(timeout))
    end

    # Runs AS3 comparison and loads the baseline. AS3 can record state on the device.
    # Requires write permission.
    def compare(timeout: nil)
      native_compare(AdaptorNative.milliseconds(timeout))
    end

    # The pure Preview. It does no I/O.
    def preview
      native_preview
    end

    # Every reason why the end result of the edits is not valid, as errors. Pure.
    def check
      native_check
    end

    # Accepts the steps that have no inverse, which Preview#irreversible gives. Without this, submit
    # and commit refuse them with bigip.qualify.irreversible.
    def accept_irreversible
      native_accept_irreversible
    end

    # Accepts an ordered plan: a change that no single driver carries runs as the groups that
    # Preview#groups gives, each in its own native transaction. Without this, submit and commit
    # refuse it with bigip.plan.ordered.
    def accept_ordered
      native_accept_ordered
    end

    # Refuses each step that has no inverse, also after an accept, with bigip.call.irreversible.
    def forbid_irreversible
      native_forbid_irreversible
    end

    # Reads the footprint again and checks it. No effect. Returns the Preview.
    def qualify(timeout: nil)
      native_qualify(AdaptorNative.milliseconds(timeout))
    end

    # Blocks while it qualifies and admits the change with the request ID.
    # It returns the admitted Run. Run#outcome can wait for the result separately.
    #
    # {Separate admission from the outcome wait}[link:../bindings/ruby/docs/checked-execution.html#find-the-admitted-run-after-a-wait-ends]
    def submit(timeout: nil)
      native_submit(AdaptorNative.milliseconds(timeout))
    end

    # Submits and waits for the Outcome. A WaitTimeoutError can carry the
    # admitted Run as Error#run. Keep this transaction and check Transaction#run
    # if the error gives no run. Use the same run to inspect or continue the change.
    #
    # {Run the held-write fixture}[link:../bindings/ruby/docs/checked-execution.html#find-the-admitted-run-after-a-wait-ends]
    def commit(timeout: nil)
      native_commit(AdaptorNative.milliseconds(timeout))
    end

    # Locks, runs each step before the switch, and stops before it. Returns a Prepared. The
    # Prepared renews the locks until its commit, its stop, the GC or the hold limit.
    def prepare(timeout: nil)
      native_prepare(AdaptorNative.milliseconds(timeout))
    end

    # Sets how long a Prepared waits for the program before it aborts, in seconds. A part of a
    # second counts as a full second.
    def hold_limit=(seconds)
      unless seconds.is_a?(Numeric) && seconds.real? && seconds.finite? && !seconds.negative?
        raise ArgumentError, "a hold limit is a number of seconds that is not negative"
      end

      native_set_hold_limit(seconds.ceil)
    end

    def inspect
      "#<#{self.class} #{request_id}>"
    end

    private

    def edit_of(key)
      Model::Kinds.edit_class(Model::Kinds.key_of(key).kind).new(self, key)
    end
  end

  # Transaction#prepare admits a Run, executes its preparation steps and
  # returns this handle with the locks held. Check #preview for any work done
  # in place before the switch. Call #commit or #stop once. Repeating either
  # raises ConflictError with code +bigip.prepare.done+. The hold limit
  # aborts a run that waits too long for that decision.
  #
  # == From preparation to switch
  #
  # {rdoc-image:../../docs/guides/execution-flow.svg:Preparation holds the run before the switch}[link:../bindings/ruby/docs/checked-execution.html#checked-execution-diagram]
  #
  # {Admission and caller waits}[link:../docs/design/async-calls.html#run-admission-and-caller-waits] ·
  # {Ruby preparation guide}[link:../bindings/ruby/docs/adaptor.html#hold-a-prepared-change]
  #
  # == Hold, commit and stop on the fixture
  #
  # With the gem installed, use <tt>ruby bindings/ruby/examples/adaptor/prepared_pool_edit.rb</tt>.
  # Expect <tt>prepared 2 committed 7 stopped 7</tt>. The first run switches
  # the pool ratio. The second stops before switching it.
  #
  # {Download the complete example}[link:../bindings/ruby/examples/adaptor/prepared_pool_edit.rb]
  #
  #   :include: adaptor/prepared_pool_edit.rb
  class Prepared
    # The Run.
    def run
      native_run
    end

    # The qualified Preview that the run prepared.
    def preview
      native_preview
    end

    # Sends the switch, then blocks for the Outcome. A wait timeout ends the
    # caller's wait. Use #run and Run#outcome to wait for the same operation.
    def commit(timeout: nil)
      native_commit(AdaptorNative.milliseconds(timeout))
    end

    # Aborts before the switch and gives up the locks. Returns the RunStatus.
    def stop
      native_stop
    end

    def inspect
      "#<#{self.class} #{run.id}>"
    end
  end
end
