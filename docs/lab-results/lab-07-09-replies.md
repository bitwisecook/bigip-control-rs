# Replies for LAB-07, LAB-09 and LAB-31

Guest: BIG-IP 21.1.0.4 build 0.0.3, Declarative Onboarding (DO) 1.47.0. Values are removed. A name in capitals is the place of a value.

## A failed inspection of DO

`GET /mgmt/shared/declarative-onboarding/inspect` replies **HTTP 200** in all three cases. The failure is only in the body. A failed reply has more keys at the top than a good one:

| Case | HTTP | Keys at the top | `result.code` |
| --- | --- | --- | --- |
| Good | 200 | `id`, `selfLink`, `result`, `declaration` | 200 |
| Antivirus host is empty, Advanced WAF provisioned | 200 | the same, and `code`, `status`, `message`, `errors` | 412 |
| DNS server without a translation address | 200 | the same, and `code`, `status`, `message`, `errors` | 412 |

### The antivirus host is empty

This is the default state of a device after Advanced WAF is provisioned.

```json
{
  "class": "Result",
  "code": 412,
  "status": "ERROR",
  "message": "Precondition failed",
  "errors": [
    "Unable to verify declaration from existing state.",
    {
      "keyword": "format",
      "dataPath": ".declaration.Common['currentSecurityWaf'].antiVirusProtection.hostname",
      "schemaPath": "#/definitions/securityWaf/properties/antiVirusProtection/properties/hostname/format",
      "params": {"format": "hostname"},
      "message": "should match format \"hostname\""
    },
    {
      "keyword": "if",
      "dataPath": "",
      "schemaPath": "#/allOf/1/if",
      "params": {"failingKeyword": "then"},
      "message": "should match \"then\" schema"
    }
  ]
}
```

### A DNS server without a translation address

```json
{
  "class": "Result",
  "code": 412,
  "status": "ERROR",
  "message": "Precondition failed",
  "errors": [
    "Unable to verify declaration from existing state.",
    {
      "keyword": "format",
      "dataPath": ".declaration.Common['SERVER'].devices[0].addressTranslation",
      "schemaPath": "#/properties/addressTranslation/format",
      "params": {"format": "f5ip"},
      "message": "should match format \"f5ip\""
    },
    {
      "keyword": "if",
      "dataPath": ".declaration.Common['SERVER']",
      "schemaPath": "#/allOf/2/if",
      "params": {"failingKeyword": "then"},
      "message": "should match \"then\" schema"
    },
    {
      "keyword": "if",
      "dataPath": "",
      "schemaPath": "#/allOf/1/if",
      "params": {"failingKeyword": "then"},
      "message": "should match \"then\" schema"
    }
  ]
}
```

### Which text is fixed

This comes from the replies above, not from the source of DO.

| Part | Origin |
| --- | --- |
| `code`, `status`, the top `message`, the first text in `errors` | Fixed |
| `keyword`, `schemaPath`, `params.format`, `params.failingKeyword`, `message` of an entry | From the DO schema. Safe to show |
| `dataPath` | The path in the declaration. It holds the **names of objects**, such as the DNS server. `currentSecurityWaf` is a fixed name |
| `params.additionalProperty` | From the declaration. In a POST, a partition name that the schema does not allow came back here |
| `declaration` | The state of the device or the text that was sent. Do not show it |

In these replies no value of a field was repeated, and the password of a user was left out of `declaration`. That is not proof for every error. To be safe, show only `keyword`, `schemaPath`, `message` of an entry, and the property names in `dataPath`.

## A Resource Administrator changes DNS, NTP and a route

tmsh over SSH, one command for each connection. The values are from documentation ranges, so they give the guest no path out. All values were restored.

| Command | Resource Administrator | Value after it | Manager |
| --- | --- | --- | --- |
| `modify sys ntp timezone ZONE` | exit 0, no output | as sent | exit 1, `Syntax Error: "ntp" unexpected argument` |
| `modify sys ntp servers replace-all-with { ADDRESS }` | exit 0, no output | as sent | the same |
| `modify sys dns name-servers replace-all-with { ADDRESS }` | exit 0, no output | as sent | exit 1, `Syntax Error: "dns" unexpected argument` |
| `modify sys dns search replace-all-with { DOMAIN }` | exit 0, no output | as sent | the same |
| `create net route NAME network NETWORK gw ADDRESS` | exit 0, no output | as sent | exit 1, `Syntax Error: "route" unexpected argument` |
| `modify net route NAME gw ADDRESS` | exit 0, no output | as sent | exit 1, `Syntax Error: one or more properties must be specified` |
| `delete net route NAME` | exit 0, no output | absent | exit 1, `Syntax Error: "route" unexpected argument` |

A role without the right to a command gets a syntax error, not an authorization error.
