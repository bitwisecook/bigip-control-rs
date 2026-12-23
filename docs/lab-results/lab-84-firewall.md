# Replies for LAB-84, the firewall

Guest: BIG-IP 21.1.0.4 build 0.0.3, AFM at `nominal`, administrator. A policy with two rules is enforced on one virtual server. A word in capitals is the place of a value.

## 1. The state

`pccdStatus` over REST and `pccd-status` in tmsh have the same words. Only this field, the times, the two modes and `activeBlob` change.

| When | Status | Compile times | Deploy times | Active blob |
| --- | --- | --- | --- | --- |
| Nothing is pending | `quiescent` | last run | last run | `pktclass1` |
| A rule changed, on-demand compilation is enabled | `pending-compilation` | old | old | `pktclass1` |
| Compiled, on-demand deploy is enabled | `pending-deployment` | new | old | `pktclass1` |
| Deployed | `quiescent` | new | new | `pktclass2` |

`uruleCount` stays 0 in all of these states, with a policy enforced. The times have a time zone offset and seconds only. `blobCreationTimeFmt` and `blobMd5Verified` are always `N/A` here.

`GET /mgmt/tm/security/firewall/current-state/stats` while quiescent, HTTP 200:

```json
{
 "kind": "tm:security:firewall:current-state:current-statestats",
 "selfLink": "https://localhost/mgmt/tm/security/firewall/current-state/stats?ver=21.1.0.4",
 "entries": {
  "https://localhost/mgmt/tm/security/firewall/current-state/0/stats": {
   "nestedStats": {
    "entries": {
     "activeBlob": {
      "description": "pktclass1"
     },
     "blobCreationTimeFmt": {
      "description": "N/A"
     },
     "blobMd5Verified": {
      "description": "N/A"
     },
     "compilationEndTimeFmt": {
      "description": "DATE 19:15:02-0800"
     },
     "compilationStartTimeFmt": {
      "description": "DATE 19:15:02-0800"
     },
     "onDemandCompilation": {
      "description": "disabled"
     },
     "onDemandRuleDeploy": {
      "description": "disabled"
     },
     "pccdStatus": {
      "description": "quiescent"
     },
     "ruleDeployEndTimeFmt": {
      "description": "DATE 19:15:03-0800"
     },
     "ruleDeployStartTimeFmt": {
      "description": "DATE 19:15:02-0800"
     },
     "uruleCount": {
      "value": 0
     }
    }
   }
  }
 }
}
```

`show security firewall current-state field-fmt`, exit 0. The header is `security firewall security`, not `current-state`:

```text
security firewall security {
    active-blob pktclass1
    blob-creation-time-fmt N/A
    blob-md5-verified N/A
    compilation-end-time-fmt DATE 19:15:02-0800
    compilation-start-time-fmt DATE 19:15:02-0800
    on-demand-compilation disabled
    on-demand-rule-deploy disabled
    pccd-status quiescent
    rule-deploy-end-time-fmt DATE 19:15:03-0800
    rule-deploy-start-time-fmt DATE 19:15:02-0800
    urule-count 0
}
```

## 2. The two modes

`GET /mgmt/tm/security/firewall/on-demand-compilation`, HTTP 200. The reply of `on-demand-rule-deploy` is the same but for its name:

```json
{
 "kind": "tm:security:firewall:on-demand-compilation:on-demand-compilationstate",
 "selfLink": "https://localhost/mgmt/tm/security/firewall/on-demand-compilation?ver=21.1.0.4",
 "mode": "disabled"
}
```

A change is a PATCH of `{"mode": "enabled"}`, HTTP 200, with the same form as the reply.

`list security firewall on-demand-compilation all-properties` does not work, and neither does the other one: `Syntax Error: "all-properties" unknown property`, exit 1. The plain `list` works. With the mode at its default it prints an empty block, `security firewall on-demand-compilation { }`, so an empty block means `disabled`. The plain form is from the evidence of 2026-12-17.

## 3. A run over REST

`POST .../on-demand-compilation` or `.../on-demand-rule-deploy` with `{"command": "run"}`.

| Run | When | HTTP | Reply |
| --- | --- | --- | --- |
| Compile | `pending-compilation` | 200 | `kind` and `"command": "run"`. The status was `pending-deployment` 6 s later |
| Deploy | `pending-deployment` | 200 | `kind` and `"command": "run"`. The status was `quiescent` 6 s later |
| Compile | `quiescent`, mode on or off | 400 | `0107199a:3: On-demand compilation can only be run when pccd status is pending-compilation, failed-compilation, or failed-deployment.` |
| Deploy | `quiescent`, mode on or off | 400 | `01071996:3: On-demand rule deploy can only be run when pccd status is pending-deployment or failed-deployment.` |
| Deploy | `pending-compilation` | 400 | the same `01071996:3` text |
| Any other command word | any | 403 | `Operation is not allowed on component /security/firewall/on-demand-compilation.` |

A 200 only says that the run was accepted. The result is in the state. The two 400 replies have `code`, `message`, `errorStack` (empty) and `apiError: 3`.

## 4. A policy with two rules

`GET /mgmt/tm/security/firewall/policy/~PARTITION~x?expandSubcollections=true`, HTTP 200:

```json
{
 "kind": "tm:security:firewall:policy:policystate",
 "name": "x",
 "partition": "PARTITION",
 "fullPath": "/PARTITION/x",
 "generation": 4398,
 "selfLink": "https://localhost/mgmt/tm/security/firewall/policy/~PARTITION~x?expandSubcollections=true&ver=21.1.0.4",
 "rulesReference": {
  "link": "https://localhost/mgmt/tm/security/firewall/policy/~PARTITION~x/rules?ver=21.1.0.4",
  "isSubcollection": true,
  "items": [
   {
    "kind": "tm:security:firewall:policy:rules:rulesstate",
    "name": "r1",
    "fullPath": "r1",
    "generation": 4397,
    "selfLink": "https://localhost/mgmt/tm/security/firewall/policy/~PARTITION~x/rules/r1?ver=21.1.0.4",
    "action": "accept",
    "ipProtocol": "tcp",
    "iruleSampleRate": 1,
    "log": "no",
    "status": "enabled",
    "source": {
     "addressLists": [
      "/PARTITION/al"
     ],
     "addressListsReference": [
      {
       "link": "https://localhost/mgmt/tm/net/address-list/~PARTITION~al?ver=21.1.0.4"
      }
     ],
     "vlans": [
      "/Common/VLAN"
     ],
     "vlansReference": [
      {
       "link": "https://localhost/mgmt/tm/net/vlan/~Common~VLAN?ver=21.1.0.4"
      }
     ],
     "addresses": [
      {
       "name": "ADDRESS_1"
      },
      {
       "name": "NETWORK_2"
      }
     ],
     "ports": [
      {
       "name": "1024-2048"
      }
     ]
    },
    "destination": {
     "ports": [
      {
       "name": "443"
      }
     ]
    }
   },
   {
    "kind": "tm:security:firewall:policy:rules:rulesstate",
    "name": "r2",
    "fullPath": "r2",
    "generation": 4398,
    "selfLink": "https://localhost/mgmt/tm/security/firewall/policy/~PARTITION~x/rules/r2?ver=21.1.0.4",
    "action": "drop",
    "ipProtocol": "any",
    "iruleSampleRate": 1,
    "log": "no",
    "status": "enabled"
   }
  ]
 }
}
```

`list security firewall policy /PARTITION/x all-properties`, exit 0. Note that tmsh prints the port 443 as `https`, and the VLAN of `/Common` without its folder:

```text
security firewall policy /PARTITION/x {
    app-service none
    description none
    partition PARTITION
    rules {
        r1 {
            action accept
            app-service none
            classification-policy none
            description none
            ip-protocol tcp
            irule none
            irule-sample-rate 1
            log no
            protocol-inspection-profile none
            rule-list none
            rule-number none
            schedule none
            service-policy none
            status enabled
            uuid none
            virtual-server none
            destination {
                address-lists none
                addresses none
                fqdns none
                geo none
                ipi-category none
                port-lists none
                ports {
                    https {
                        app-service none
                        description none
                    }
                }
                zones none
            }
            icmp none
            source {
                address-lists {
                    /PARTITION/al
                }
                addresses {
                    ADDRESS_1 {
                        app-service none
                        description none
                    }
                    NETWORK_2 {
                        app-service none
                        description none
                    }
                }
                fqdns none
                geo none
                identity {
                    subscriber-groups none
                    subscribers none
                    user-groups none
                    user-lists none
                    users none
                }
                ipi-category none
                port-lists none
                ports {
                    1024-2048 {
                        app-service none
                        description none
                    }
                }
                vlans {
                    VLAN
                }
                zones none
            }
        }
        r2 {
            action drop
            app-service none
            classification-policy none
            description none
            ip-protocol any
            irule none
            irule-sample-rate 1
            log no
            protocol-inspection-profile none
            rule-list none
            rule-number none
            schedule none
            service-policy none
            status enabled
            uuid none
            virtual-server none
            destination {
                address-lists none
                addresses none
                fqdns none
                geo none
                ipi-category none
                port-lists none
                ports none
                zones none
            }
            icmp none
            source {
                address-lists none
                addresses none
                fqdns none
                geo none
                identity {
                    subscriber-groups none
                    subscribers none
                    user-groups none
                    user-lists none
                    users none
                }
                ipi-category none
                port-lists none
                ports none
                vlans none
                zones none
            }
        }
    }
}
```

## 5. A PATCH of one part of `source`

The rule had two addresses, an address list, a port range and a VLAN in `source`, and a port in `destination`.

| Body | HTTP | Result |
| --- | --- | --- |
| `{"source": {"addressLists": [OTHER]}}` | 200 | The list is replaced. **Addresses, ports and VLANs stay.** `destination` stays |
| `{"source": {"addresses": [{"name": ADDRESS}]}}` | 200 | Both addresses are replaced by the new one. The rest stays |
| `{"source": {}}` | 200 | Nothing changes |
| `{"source": {"addressLists": []}}` | 200 | The list is removed. The rest stays |
| `{"destination": {"ports": [{"name": PORT}]}}` | 200 | The port is replaced. `source` stays |

So a PATCH merges one level into `source` and `destination`, and replaces each list as a whole.
