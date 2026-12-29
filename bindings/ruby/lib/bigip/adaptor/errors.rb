# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"
require "timeout"

module BigIP
  # Shared fields and retry information for adaptor errors.
  #
  # Rescue a specific subtype for a condition your program can handle. Use
  # <tt>rescue BigIP::Error</tt> to catch the shared taxonomy. Read #code for a
  # stable diagnostic, #delivery for what the exchange established, and
  # #retryable? before repeating the same request. Delivery evidence belongs to
  # that invocation. Use the journal to inspect whether an admitted change took effect.
  # For InDoubtError, save #run_id and recover the original run.
  #
  # {Interpret a refused or uncertain result}[link:../bindings/ruby/docs/checked-execution.html#interpret-a-refused-or-uncertain-result]
  module Error
    # What the device said. For people and tests only.
    class NativeInfo
      attr_reader :status, :message_id, :text

      def initialize(status, message_id, text)
        @status = status
        @message_id = message_id&.dup&.freeze
        @text = text.to_s.dup.freeze
        freeze
      end
    end

    # The class, the delivery and the code of the last try of an attempt in doubt.
    class LastAttempt
      attr_reader :error_class, :delivery, :code

      def initialize(error_class, delivery, code)
        @error_class = error_class&.dup&.freeze
        @delivery = delivery&.dup&.freeze
        @code = code&.dup&.freeze
        freeze
      end
    end

    # One failed try of an exchange: its time in milliseconds since 1970, its class, its delivery
    # and its code.
    class Attempt
      attr_reader :at, :error_class, :delivery, :code

      def initialize(at, error_class, delivery, code)
        @at = at.is_a?(Integer) ? at : nil
        @error_class = error_class.to_s.dup.freeze
        @delivery = delivery.to_s.dup.freeze
        @code = code.to_s.dup.freeze
        freeze
      end
    end

    # A stable code with a namespace, such as "bigip.preview.changed".
    attr_reader :code
    # The class of the taxonomy, such as "stale". "unknown" for a class that this version does not
    # know.
    attr_reader :error_class
    # The advice: "never", "refresh", "after-delay", "inspect-attempt" or "operator-action".
    attr_reader :retry_advice
    # The delay in seconds of the advice "after-delay", or nil.
    attr_reader :retry_after
    # "not-sent", "maybe-delivered" or "answered", from the transport.
    attr_reader :delivery
    # The name of the operation, such as "adaptor.commit", or nil.
    attr_reader :operation
    # The object, the key and the field path, or nil.
    attr_reader :target
    # The authority of the device, or nil.
    attr_reader :device
    # The layer and the driver, such as "driver:rest", or nil.
    attr_reader :source
    # A NativeInfo, with the HTTP status of the device.
    attr_reader :native
    # An Array of Attempt: each failed try of the exchange, the oldest first.
    attr_reader :attempts
    # The ID of the run, when a wait stopped after admission, or for an error in doubt. Else nil.
    attr_reader :run_id
    # The whole record of the library, as a frozen Hash.
    attr_reader :record

    # True only when the class and the delivery permit a second try of the same request.
    def retryable?
      @retryable
    end

    # Looks up the existing Run in the attached adaptor's journal. Returns
    # nil if there is no #run_id or no adaptor. Run#outcome can continue the run.
    #
    # {Reopen the original run}[link:../bindings/ruby/docs/checked-execution.html#recover-the-same-run]
    def run
      @run_id && @adaptor&.run(@run_id)
    end

    def inspect
      "#<#{self.class} #{error_class} #{code}: #{message}>"
    end

    private

    def fill(record, adaptor)
      @record = record
      @adaptor = adaptor
      @code = record["code"].to_s.freeze
      @error_class = record["class"].to_s.freeze
      advice = record["retry"]
      advice = {} unless advice.is_a?(Hash)
      @retry_advice = text(advice["advice"] || record["retry"])
      seconds = record["retry_after"] || advice["seconds"]
      @retry_after = seconds.is_a?(Numeric) && seconds.positive? ? seconds : nil
      @delivery = text(record["delivery"])
      @operation = text(record["operation"], "name")
      @target = text(record["target"], "object")
      @device = text(record["device"], "authority")
      @source = text(record["source"])
      @run_id = text(record["run"])
      native = record["native"] || {}
      @native = NativeInfo.new(native["status"], native["message_id"], native["text"])
      @attempts = Array(record["attempts"]).map do |item|
        Attempt.new(item["at"], item["class"], item["delivery"], item["code"])
      end.freeze
      @retryable = record["retryable"] == true
    end

    # The text of a value, or of one key of it when the record has an object there.
    def text(value, key = nil)
      value = value[key] if key && value.is_a?(Hash)
      value.is_a?(String) ? value.dup.freeze : nil
    end
  end

  # The request is not correct: a field, a value, a path, a plan. Fix the input.
  class InvalidError < ArgumentError; include Error; end
  # The build, the driver or the module cannot do this.
  class UnsupportedError < StandardError; include Error; end
  # A secret, a file or a value is not available. Supply it.
  class MissingInputError < KeyError; include Error; end
  # The device refused the credentials, also after one new login.
  class UnauthenticatedError < StandardError; include Error; end
  # The role or the partition does not permit the operation.
  class DeniedError < StandardError; include Error; end
  # The object, the file or the task does not exist.
  class NotFoundError < KeyError; include Error; end
  # A property reached a link or a kind that the view did not load. Load it, then read again.
  class NotLoadedError < KeyError; include Error; end
  # The object exists, a lock is held, or a fence exists. Read again and plan again.
  class ConflictError < StandardError; include Error; end

  # An attempt of a different run committed the same fence.
  class LostRaceError < ConflictError
    # The run that won, or nil.
    attr_reader :winner

    private

    def fill(record, adaptor)
      super
      @winner = record["winner"]&.freeze
    end
  end

  # The baseline changed after the plan. Read again and plan again.
  class StaleError < StandardError; include Error; end
  # The device examined the change and refused it. Fix the change.
  class RefusedError < StandardError
    include Error

    # The native step that the device refused, or nil.
    attr_reader :step

    private

    def fill(record, adaptor)
      super
      @step = text(record["step"])
    end
  end

  # The device or a service did not answer, after the retries. Try later.
  class UnavailableError < IOError; include Error; end
  # A limit of the device or of the caller, after the retries.
  class ExhaustedError < StandardError; include Error; end
  # A deadline of the run passed before an effect was possibly delivered. A limit of a wait is
  # never this type: it is a WaitTimeoutError.
  class DeadlineError < StandardError; include Error; end
  # The caller cancelled. After admission, only the wait stopped, and #run has the run.
  class CancelledError < StandardError; include Error; end

  # The caller's +timeout:+ ended the wait. An admitted run can still finish.
  # Use Error#run or save Error#run_id when available. The taxonomy class is
  # "cancelled" and the code is "bigip.wait.timeout".
  #
  # If the error carries no run, keep the original transaction and check
  # Transaction#run after admission settles.
  #
  # {Recover after a stopped wait}[link:../bindings/ruby/docs/checked-execution.html#interpret-a-refused-or-uncertain-result] ·
  # {Run the held-write fixture}[link:../bindings/ruby/docs/checked-execution.html#find-the-admitted-run-after-a-wait-ends]
  class WaitTimeoutError < Timeout::Error; include Error; end

  # A change may have taken effect. Save Error#run_id and use Adaptor#run with the same
  # journal. Run#status reads the journal and Run#outcome can resolve the existing attempt.
  # Error#run gives the same handle when the error has an adaptor attached.
  # The last attempt's delivery describes that invocation. Check the existing
  # run for readback evidence. InDoubtError#retryable? is false.
  #
  # {Recover the run after a lost reply}[link:../bindings/ruby/docs/checked-execution.html#recover-the-same-run] ·
  # {Restart with a saved run}[link:../docs/design/async-calls.html#recovering-an-admitted-run]
  class InDoubtError < StandardError
    include Error

    # An opaque reference to the attempt.
    attr_reader :attempt
    # A LastAttempt: the class, the delivery and the code of the last try.
    attr_reader :last_attempt

    def retryable?
      false
    end

    private

    def fill(record, adaptor)
      super
      @attempt = record["attempt"]&.freeze
      last = record["last_attempt"] || {}
      @last_attempt = LastAttempt.new(last["class"], last["delivery"], last["code"])
    end
  end

  # Some items or participants failed, and others succeeded. #outcomes has each one, and #items has
  # the error of each item that failed. The error does not take the class of an item: handle each
  # item. A retry of one item is safe only when its own retryable? permits it.
  class PartialError < StandardError
    include Error

    # An Array of pairs: the name of each item, and nil for a success or its error.
    attr_reader :outcomes
    # An Array of the errors of the items that failed, in the order of #outcomes.
    attr_reader :items

    def retryable?
      false
    end

    private

    def fill(record, adaptor)
      super
      @outcomes = Array(record["outcomes"]).map do |name, item|
        [name.to_s.freeze, item && ErrorRecord.value(item, adaptor)].freeze
      end.freeze
      @items = @outcomes.map(&:last).compact.freeze
    end
  end

  # A digest, a readback, an audit or an invariant does not agree. Stop, and report.
  class IntegrityError < StandardError; include Error; end
  # A fault in the library. Report it.
  class InternalError < RuntimeError; include Error; end
  # A class that this version does not know. It is never retryable.
  class UnknownError < StandardError; include Error; end

  # Makes the error of one record of the library.
  module ErrorRecord # :nodoc:
    TYPES = {
      "invalid" => InvalidError, "unsupported" => UnsupportedError, "missing-input" => MissingInputError,
      "unauthenticated" => UnauthenticatedError, "denied" => DeniedError, "not-found" => NotFoundError,
      "conflict" => ConflictError, "stale" => StaleError, "refused" => RefusedError,
      "unavailable" => UnavailableError, "exhausted" => ExhaustedError, "deadline" => DeadlineError,
      "cancelled" => CancelledError, "integrity" => IntegrityError, "internal" => InternalError
    }.freeze
    WAIT_TIMEOUT = "bigip.wait.timeout"

    # The fields of the C accessors win over the record, which has the same names. A field that
    # the record has as an object, such as "retry" or "operation", keeps the object.
    def self.record_of(fields)
      record = begin
        JSON.parse(fields["record"].to_s)
      rescue JSON::ParserError
        {}
      end
      record = {} unless record.is_a?(Hash)
      fields.each do |name, value|
        next if %w[record native_status cause].include?(name) || value.nil? || record[name].is_a?(Hash)

        record[name] = value
      end
      if fields["native_status"]
        record["native"] = (record["native"] || {}).merge("status" => fields["native_status"])
      end
      record
    end

    # The error of the fields of the native module, for a raise. Its cause is not set: the raise
    # sets it.
    def self.from_fields(fields, adaptor)
      build(record_of(fields), adaptor)
    end

    # The error of the layer below, from the fields of the native module or from the record.
    def self.cause_of(fields, adaptor)
      return value_of_fields(fields["cause"], adaptor) if fields["cause"].is_a?(Hash)

      cause = record_of(fields)["cause"]
      cause.is_a?(Hash) ? value(cause, adaptor) : nil
    end

    # The error of the fields of the native module, with its cause, for an error that is not
    # raised.
    def self.value_of_fields(fields, adaptor)
      chained(from_fields(fields, adaptor), cause_of(fields, adaptor))
    end

    # The error of a record, with its cause, for an error that is not raised.
    def self.value(record, adaptor)
      cause = record["cause"].is_a?(Hash) ? value(record["cause"], adaptor) : nil
      chained(build(record, adaptor), cause)
    end

    # Ruby sets the cause of an error only when it raises it.
    def self.chained(error, cause)
      return error if cause.nil?

      begin
        raise error, cause: cause
      rescue Exception => raised # rubocop:disable Lint/RescueException
        raised
      end
    end

    def self.build(record, adaptor)
      type = type_of(record)
      record = record.merge("retryable" => false) if type == UnknownError
      error = type.new(record["message"].to_s)
      error.__send__(:fill, AdaptorNative.deep_freeze(record), adaptor)
      error
    end

    def self.type_of(record)
      case record["kind"]
      when "in-doubt" then return InDoubtError
      when "partial" then return PartialError
      when "lost-race" then return LostRaceError
      end
      return WaitTimeoutError if record["code"] == WAIT_TIMEOUT
      return NotLoadedError if record["code"] == "bigip.view.not-loaded"

      TYPES.fetch(record["class"], UnknownError)
    end
  end
  private_constant :ErrorRecord
end
