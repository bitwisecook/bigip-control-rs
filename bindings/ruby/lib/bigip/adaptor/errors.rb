# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"
require "timeout"

module BigIP
  # The errors of the front door: one taxonomy, with one type for each class.
  #
  # Each class extends the built-in class with the same meaning, and includes this module. Thus
  # <tt>rescue BigIP::Error</tt> catches each one, and <tt>rescue KeyError</tt> catches a
  # NotFoundError. #retryable? is the one retry question. An InDoubtError extends only
  # StandardError: an effect was possibly applied, so keep its #run and never send again.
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

    # A stable code with a namespace, such as "bigip.preview.changed".
    attr_reader :code
    # The class of the taxonomy, such as "stale". "unknown" for a class that this version does not
    # know.
    attr_reader :error_class
    # The advice: "never", "refresh", "after-delay", "inspect-attempt" or "operator-action".
    attr_reader :retry_advice
    # "not-sent", "maybe-delivered" or "answered", from the transport.
    attr_reader :delivery
    # The name of the operation, or nil.
    attr_reader :operation
    # The object, the key and the field path, or nil.
    attr_reader :target
    # A NativeInfo, with the HTTP status of the device.
    attr_reader :native
    # The ID of the run, when a wait stopped after admission, or for an error in doubt. Else nil.
    attr_reader :run_id
    # The whole record of the library, as a frozen Hash.
    attr_reader :record

    # True only when the class and the delivery permit a second try of the same request.
    def retryable?
      @retryable
    end

    # The Run of #run_id, or nil. run.outcome waits for the outcome. This reads the journal.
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
      @retry_advice = record["retry"]&.freeze
      @delivery = record["delivery"]&.freeze
      @operation = record["operation"]&.freeze
      @target = record["target"]&.freeze
      @run_id = record["run"]&.freeze
      native = record["native"] || {}
      @native = NativeInfo.new(native["status"], native["message_id"], native["text"])
      @retryable = record["retryable"] == true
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
  class RefusedError < StandardError; include Error; end
  # The device or a service did not answer, after the retries. Try later.
  class UnavailableError < IOError; include Error; end
  # A limit of the device or of the caller, after the retries.
  class ExhaustedError < StandardError; include Error; end
  # A deadline of the run passed before an effect was possibly delivered. A limit of a wait is
  # never this type: it is a WaitTimeoutError.
  class DeadlineError < StandardError; include Error; end
  # The caller cancelled. After admission, only the wait stopped, and #run has the run.
  class CancelledError < StandardError; include Error; end

  # The +timeout:+ of a wait passed. This ends the wait, never the run: after admission the run
  # continues, and #run has it. The class is "cancelled" and the code "bigip.wait.timeout".
  class WaitTimeoutError < Timeout::Error; include Error; end

  # An effect was possibly applied. Keep #run_id, and call run.outcome later. Never send again.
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

  # Some items or participants failed, and others succeeded. #outcomes has each one.
  class PartialError < StandardError
    include Error

    # An Array of pairs: the name of each item, and nil for a success or its error.
    attr_reader :outcomes

    def retryable?
      false
    end

    private

    def fill(record, adaptor)
      super
      @outcomes = Array(record["outcomes"]).map do |name, item|
        [name.to_s.freeze, item && ErrorRecord.build(item, adaptor)].freeze
      end.freeze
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

    # The fields of the C accessors win over the record, which has the same names.
    def self.from_fields(fields, adaptor)
      record = begin
        JSON.parse(fields["record"].to_s)
      rescue JSON::ParserError
        {}
      end
      record = {} unless record.is_a?(Hash)
      fields.each do |name, value|
        next if name == "record" || name == "native_status" || value.nil?

        record[name] = value
      end
      if fields["native_status"]
        record["native"] = (record["native"] || {}).merge("status" => fields["native_status"])
      end
      build(record, adaptor)
    end

    def self.build(record, adaptor)
      type = type_of(record)
      record = record.merge("retryable" => false) if type == UnknownError
      error = type.new(record["message"].to_s)
      error.__send__(:fill, Front.deep_freeze(record), adaptor)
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
