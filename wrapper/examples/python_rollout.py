# SPDX-License-Identifier: MIT

import sys
from pathlib import Path
from f5orchestrator import FixtureRollout

# Pass checkout-two-site-release.json as the first argument.
manifest = Path(sys.argv[1]).read_text(encoding="utf-8")
release = FixtureRollout.from_json(manifest)
release.apply()
assert release.weights("east").green == 500
assert release.weights("west").green == 0

failed = release.apply(reject_site="west")
assert failed.failure is not None
assert release.weights("east").green == 500
assert release.weights("west").green == 0
assert not failed.pending
print(failed.failure)

release = FixtureRollout.from_json(manifest)
release.apply()
release.apply()
assert all(release.weights(site).green == 10_000 for site in ("east", "west"))
print("Both sites promoted to green")
