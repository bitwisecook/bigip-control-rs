# SDK integration queue

Check this repository's open pull request count, including drafts, before opening a review. Keep the queue below ten open reviews. At nine or more, continue on an existing integration review or keep the commits on a local branch until a review slot opens.

Keep one open review per integration line. Add subsequent native bindings, browser support, documentation, and fixes to that review when they share the same integration target.

Preserve commit ancestry when consolidating reviews. Qualify the combined revision against the target branch. After it lands, verify the exact review heads on the published target before recording covered reviews as complete. Preserve reviews with unique work until their integration is verified.
