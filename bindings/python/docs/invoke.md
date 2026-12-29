# invoke

[Python manual](index.md#api-reference) · [Native `invoke`](../../../python-api/api/bigip_control.invoke.html#bigip_control.invoke) · [Binding layers](layers.md)

Run one version 1 operation. The response is a dictionary with `version` and one of `result` or `error`. The [operation reference](../../protocol/docs/README.md) gives the request and the response of each operation.

<a id="operation-envelope-diagram"></a>

<!-- diagram: linked python-interpret-input -->

![The operation name and input enter the Python API. The call returns a result or error envelope.](../../../docs/guides/python-interpret-input.svg)

## Parse a monitor policy

Pass the monitor path to the version 1 `monitor_policy` operation. The
result reports that all selected monitors must succeed.

<a id="invoke-example"></a>

<!-- example-links: invoke -->

```python
from bigip_control import invoke

# Send one operation with its input. The answer has a result or an error.
response = invoke("monitor_policy", "/Common/tcp")
assert response["result"]["mode"] == "all_of"
```

```python
def invoke(operation: str, input_data: object) -> dict[str, object]
```
