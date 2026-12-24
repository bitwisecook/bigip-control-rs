# invoke

[Python manual](index.md#api-reference)

Run one version 1 operation. The response is a dictionary with `version` and one of `result` or `error`. The [operation reference](../../protocol/docs/README.md) gives the request and the response of each operation.

## Example

```python
from bigip_control import invoke

# Send one operation with its input. The answer has a result or an error.
response = invoke("monitor_policy", "/Common/tcp")
assert response["result"]["mode"] == "all_of"
```

```python
def invoke(operation: str, input_data: object) -> dict[str, object]
```
