# iApps LX block replies: activate, deactivate, bound update and failed bind

Device: lab3, BIG-IP VE 21.1.0.4 build 0.0.3. Carrier: raw iControl REST as `admin`, 2026-12-23, 02:04Z to 02:06Z. Evidence: `labq-LAB-71-2026-12-23.txt` in the extract store. The block was a scratch instance with one string input and the `noop` processor of the device, except where a failed bind is described.

## 1. The body of the 202 reply

Yes. For activate (`PATCH {"state":"BINDING"}`) and for deactivate (`PATCH {"state":"UNBINDING"}`), the reply is 202 and the body is the whole block: `id`, `name`, `state`, `generation`, `lastUpdateMicros`, `kind` (`shared:iapp:blocks:blockstate`), `selfLink`, `baseReference`, `configurationProcessorReference`, both timeouts, `configProcessorAffinity` and `inputProperties`. The input values are in it, so it is not safe to log. It has no task ID.

## 2. Generation

| Step | Before | In the 202 reply | At the end |
| --- | --- | --- | --- |
| Activate | `UNBOUND`, 1 | `BINDING`, 2 | `BOUND`, 3 |
| Deactivate | `BOUND`, 3 | `UNBINDING`, 4 | `UNBOUND`, 5 |

Each request adds one, and the end of the transition adds one more. With `noop`, the end state was there at the first read, less than 0.1 s after the reply.

In one case, a newly made template had generation 15, not 1. Do not assume that a new block starts at 1.

## 3. Input update of a bound instance without a state

Reply 400:

```json
{"code": 400, "message": "Unable to PATCH block <id> from BOUND to BOUND state", "referer": "<address>", "restOperationId": 6838434, "kind": ":resterrorresponse"}
```

The block is unchanged after it: `BOUND`, generation 3, same `lastUpdateMicros`, old input value. An earlier run on the same guest showed that the same update with `"state":"BINDING"` is accepted.

## 4. The state that a failed bind leaves (LAB-71)

In every case, activate still answers 202 with `BINDING` and generation 2. The failure shows only in later reads, as `ERROR` with an `error` text and generation 3.

| Cause | Time to `ERROR` | `error` |
| --- | --- | --- |
| The processor reports an error to the platform | under 0.2 s | The text of the processor |
| The processor refuses the request | under 0.1 s | The HTTP exception, **with the original request body** |
| The processor does not exist | about 61 s, though `configProcessorTimeoutSeconds` is 30 | `Config processor is not available: java.util.concurrent.TimeoutException: Unavailable: …` |

While it is still `BINDING`, a second activate gets 400 (`from BINDING to BINDING state`), and a deactivate gets 400 (`Unable to handle UNBINDING on the block … when pending operation`). A delete gets 400 too.

From `ERROR`:

- Activate is accepted: 202, `BINDING`, generation 4, then `ERROR`, generation 5.
- Deactivate is accepted: 202, `UNBINDING`, generation 6. It reaches `UNBOUND`, generation 7, only if the processor answers. With a missing processor, or one that answers the delete with 200 and no task update, it stays `UNBINDING` at first and then goes back to `ERROR` (generation 5 and 7). Both were `ERROR` when read about 50 to 60 s later. The device then accepts a delete of the block in `ERROR`.

Two points for the code:

1. **The `error` text can hold the input values.** In the refused case it repeated the whole block, with `inputProperties`. Treat it as secret: do not put it in an error, a log or the journal.
2. A wait of 30 s is too short to see a failed bind when the processor is missing.
