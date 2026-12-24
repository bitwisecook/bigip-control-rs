# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
  module Model
    # The changes to one object, held in a Transaction. Transaction#edit gives it.
    class KindEdit
      # The kind, such as "ltm/pool".
      KIND = ""

      # Edits an object, or the object of a Key, of the kind of the class.
      def initialize(tx, target, path = [])
        key = Kinds.key_of(target)
        if path.empty? && key.kind != self.class::KIND
          raise TypeError, "#{self.class} edits #{self.class::KIND}, not #{key.kind}"
        end

        @tx = tx
        @ref = key
        @path = path.dup.freeze
        freeze
      end

      # The Key of the edited object. A part gives the Key of its owner.
      attr_reader :ref

      def inspect
        "#<#{self.class} #{(@path.empty? ? [@ref.name] : [@ref.name, *@path]).join(' ')}>"
      end

      private

      # The names of these methods start with "_": no field has such a name.

      def _set(id, write, value)
        path = @path + [id]
        case value
        when nil then Kernel.raise ArgumentError, "nil cannot set #{id}: call the clear_ method of the field"
        when Pending then @tx.pending(@ref, path, value.source)
        when SecretToken then @tx.secret(@ref, path, value)
        else @tx.set(@ref, path, write.call(value))
        end
      end

      def _clear(id)
        @tx.clear(@ref, @path + [id])
        self
      end

      def _parts(id, kind)
        PartsEdit.new(@tx, @ref, @path + [id], kind)
      end
    end

    # The parts of an edited object, such as the members of a pool, by name.
    class PartsEdit
      # Only a member of a pool has the partition of its pool.
      MEMBERS = "ltm/pool/members"
      private_constant :MEMBERS

      def initialize(tx, ref, path, kind) # :nodoc:
        @tx = tx
        @ref = ref
        @path = path.freeze
        @kind = kind
        freeze
      end

      # The edit of one part, by its full name. The name of a member can be short, and is then in the
      # partition of the pool. With a block, it gives the edit to the block.
      def [](name)
        edit = Kinds.edit_class(@kind).new(@tx, @ref, @path + [full(name)])
        yield edit if block_given?
        edit
      end

      # Removes one part, and leaves the others.
      def delete(name)
        @tx.delete(@ref.part(@kind, full(name)))
        self
      end

      def inspect
        "#<#{self.class} #{@ref.name} #{@path.join(' ')}>"
      end

      private

      def full(name)
        name = Kinds.name_of(name)
        return name if @kind != MEMBERS || name.start_with?("/")

        "/#{@ref.name.split('/')[1] || 'Common'}/#{name}"
      end
    end
  end
end
