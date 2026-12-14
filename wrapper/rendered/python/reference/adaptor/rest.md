# Python IControlRest driver

[Python adaptor](index.md) · [REST method reference](../../../tcl-reference/rest/index.html)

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
