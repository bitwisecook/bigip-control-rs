# Read a BIG-IP snapshot in C

Use the native C adaptor for a typed read. Its load is synchronous.
The view owns the objects and strings that its getters return.

[Adaptor architecture](../../../docs/design/api/adapter.md) ·
[Object model](../../../docs/design/object-model.md#read-evidence-and-draft-changes) ·
[Observation](../../../docs/glossary.rst#term-Observation) ·
[View](../../../docs/glossary.rst#term-View)

<a id="observation-flow"></a>

<!-- diagram: linked observation-flow -->

![An adaptor loads evidence into a view. A separate draft and preview lead to checked execution.](../../../docs/guides/observation-flow.svg)

[Read evidence](../../../docs/design/object-model.md#read-evidence-and-draft-changes) ·
[Draft a change](../../../docs/design/object-model.md#changes-to-objects) ·
[Inspect a preview](../../../docs/design/layers.md#see-the-preview)

## Read a listener and its pool

The sample uses a saved SCF as its source. Open an archive driver through
the adaptor. Load the virtual server and follow its default-pool link.
The load reads the source. Access to the returned view reads the saved
evidence in memory.

Use the observation to decide what to inspect next. To change
configuration, create a transaction against a writable authority. Use a
fresh load or checked preview when that change depends on current device
state. See [Errors and recovery](errors-and-recovery.md) for admission
and stale evidence.

<a id="load-the-linked-objects"></a>

```c
const char *kind = BIGIP_LTM_VIRTUAL_KIND;
const char *const follow[] = {"default-pool.monitor", "rules"};
const bigip_load_options options = {
    .kinds = &kind, .kind_count = 1, .follow = follow, .follow_count = 2,
};
bigip_view *view = NULL;
bigip_error *error = NULL;
bigip_result status = bigip_device_load(device, &options, &view, &error);
```

Check `status` before using the view. Handle and release the owned error
on failure. On success, use the generated getters to follow the pool.
Call `bigip_view_free(view)` after the last use of its objects.

[Native load](../../../c-family-api/control_8h.html#a59abcf91839fd2a424b34bd20510172a) ·
[Archive example in Doxygen](../../../c-family-api/c_archive_example.html)

## Run the archive example

From the source root, set `BIGIP_SDK` to the SDK root. This is the Linux
compile command. See the [build guide](../../../docs/build-bindings.md)
for native dependencies.

```sh
cc -std=c11 -I"$BIGIP_SDK/include" bindings/c/examples/adaptor/archive.c \
  "$BIGIP_SDK/lib/libbigip-control.a" -lpthread -ldl -lm -o archive-c
./archive-c scf fixtures/archive-objects.scf
```

Look for the default pool `/Tenant/App/backend` and the member address
`192.0.2.21` on port 8443. The sample reads the archive without a device.

[Download the example](../examples/adaptor/archive.c) ·
[Download the SCF](../../../fixtures/archive-objects.scf)

<a id="complete-archive-example"></a>

<details>
<summary>Complete C example</summary>

<!-- example: source bindings/c/examples/adaptor/archive.c -->

</details>
