# Python IControlRest driver

[Python adaptor](index.md) · [REST method reference](../../../python-reference/rest/index.html)

```python
drivers.IControlRest(host, username, password, port=443, verify_tls=True, timeout=30.0)
```

The adaptor connects over HTTPS and verifies device identity at construction.
Use the identified writer when binding this driver to an estate authority.

```python
from f5orchestrator import adaptor, drivers

config = drivers.IControlRest("ltm.example.net", "reader", password)
client = adaptor.Adaptor(driver=config)
```

[Observe a projection](observe.md) · [Preview an estate with drivers](../estate/preview-with-drivers.md)

## Inspect a catalogued route

```python
from f5orchestrator import drivers, estate

driver = drivers.IControlRest("ltm.example.net", "reader", password)
reply = estate.inspect_rest(driver, "GET", "/mgmt/tm/ltm/virtual",
                            query={"$select": "name,partition,destination,pool", "$top": "10"})
```

The result preserves the native HTTP status, repeated header pairs and
body. Inspect the status and the response document. Use `parameters`
for ordered template substitutions. GET, HEAD and OPTIONS are supported.
[REST routes and methods](../../../python-reference/rest/index.html)
