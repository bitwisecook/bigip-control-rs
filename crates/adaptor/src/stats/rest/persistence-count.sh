# SPDX-License-Identifier: MIT
# Keep native output on the device. The extra byte detects truncation, and
# pipefail retains tmsh and timeout failures even when awk reports a count.
set -o pipefail
export LC_ALL=C
{
    # Route stdout straight to the bounded projection. Consume stderr in a
    # separate pipe and forward only a fixed diagnostic marker.
    timeout -k 2 10 tmsh -q -c "$1" 2>&1 1>&4 4>&- |
        {
            diagnostic="$(head -c 1 | wc -c)" || exit 1
            if [ "$diagnostic" -ne 0 ]; then
                printf '\n__bigip_persistence_diagnostic\n' >&4
            fi
        }
} 4>&1 |
    head -c "$(($2 + 1))" |
    awk -v limit="$2" -v title="$3" -v footer="$4" -v report="$5" '
        {
            bytes += length($0) + 1
            if (bytes > limit) { bad = 1; exit }
            sub(/^[[:space:]]+/, "")
            sub(/[[:space:]]+$/, "")
            if ($0 == "") next
            if ($0 == "__bigip_persistence_diagnostic" || ended) { bad = 1; exit }
            if (!started) {
                if ($0 != title) { bad = 1; exit }
                started = 1
                next
            }
            if ($0 == title) { bad = 1; exit }
            if (index($0, footer) == 1) {
                total = substr($0, length(footer) + 1)
                if (total !~ /^[0-9]+$/) { bad = 1; exit }
                ended = 1
                next
            }
            rows++
        }
        END {
            if (bad || !ended || total + 0 != rows + 0) exit 1
            printf "%s%d\n", report, rows
        }' 2>/dev/null
