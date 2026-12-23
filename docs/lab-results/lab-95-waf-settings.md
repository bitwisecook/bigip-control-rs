# LAB-95: WAF settings that LAB-91 did not read

Raw REST replies of lab3, BIG-IP 21.1.0.4 build 0.0.3, 2026-12-23, throwaway policy from `POLICY_TEMPLATE_RAPID_DEPLOYMENT`, removed after the run. No other request ran. In a `changed` line, each field shows its value before and after.

```text
# LAB-95 lab3 raw REST 2026-12-23T09:25:56Z
create 201 7wD7Gh0iY2TjoYY0qtmrCw
references: ['accessProfileReference', 'actionItemReference', 'auditLogReference', 'behavioralEnforcementReference', 'blockingSettingReference', 'bruteForceAttackPreventionReference', 'characterSetReference', 'cookieReference', 'cookieSettingsReference', 'csrfProtectionReference', 'csrfUrlReference', 'dataGuardReference', 'databaseProtectionReference', 'deceptionResponsePageReference', 'deceptionSettingsReference', 'disabledActionItemReference', 'disallowedGeolocationReference', 'extractionReference', 'filetypeReference', 'flowReference', 'generalReference', 'graphqlProfileReference', 'gwtProfileReference', 'headerReference', 'headerSettingsReference', 'historyRevisionReference', 'hostNameReference', 'idlFileReference', 'ipIntelligenceReference', 'jsonProfileReference', 'jsonValidationFileReference', 'loginEnforcementReference', 'loginPageReference', 'methodReference', 'microserviceReference', 'navigationParameterReference', 'openApiFileReference', 'parameterReference', 'plainTextProfileReference', 'policyAntivirusReference', 'policyBuilderCentralConfigurationReference', 'policyBuilderCookieReference', 'policyBuilderFiletypeReference', 'policyBuilderHeaderReference', 'policyBuilderParameterReference', 'policyBuilderRedirectionProtectionReference', 'policyBuilderReference', 'policyBuilderServerTechnologiesReference', 'policyBuilderSessionsAndLoginsReference', 'policyBuilderUrlReference', 'redirectionProtectionDomainReference', 'redirectionProtectionReference', 'responsePageReference', 'sectionReference', 'sensitiveParameterReference', 'serverTechnologyReference', 'sessionAwarenessSettingsReference', 'sessionTrackingStatusReference', 'signatureReference', 'signatureRequirementReference', 'signatureSetReference', 'signatureSettingReference', 'ssrfHostReference', 'suggestionReference', 'templateReference', 'threatCampaignReference', 'threatCampaignSettingReference', 'urlReference', 'vulnerabilityAssessmentReference', 'vulnerabilityReference', 'webhookReference', 'websocketUrlReference', 'whitelistIpReference', 'xmlProfileReference', 'xmlValidationFileReference']

-- GET behavioral-enforcement: HTTP 200
{
 "enableBlockingLikelyMaliciousTransactions": true,
 "violationReferences": [
  {
   "link": "https://localhost/mgmt/tm/asm/violations/YH5KQ3dCO_7jzSu7dGbPLg?ver=21.1.0",
   "name": "VIOL_CONVICTION"
  },
  {
   "link": "https://localhost/mgmt/tm/asm/violations/bCMmNtbYWEY79hTnROe4eA?ver=21.1.0",
   "name": "VIOL_THREAT_ANALYSIS"
  },
  {
   "link": "https://localhost/mgmt/tm/asm/violations/P9uEsC4TNCXAGhfVltT7kg?ver=21.1.0",
   "name": "VIOL_BLOCKING_CONDITION"
  },
  {
   "link": "https://localhost/mgmt/tm/asm/violations/YX21wonpLfithT3MpHJ9Pw?ver=21.1.0",
   "name": "VIOL_THREAT_CAMPAIGN"
  },
  {
   "link": "https://localhost/mgmt/tm/asm/violations/XMH6AfRNQeM8q0Ouwelvtg?ver=21.1.0",
   "name": "VIOL_BLACKLISTED_IP"
  },
  {
   "link": "https://localhost/mgmt/tm/asm/violations/GRBzLnLpxuzm2dcWZQr76A?ver=21.1.0",
   "name": "VIOL_GEOLOCATION"
  }
 ],
 "enableBlockingSuspiciousTransactions": false,
 "kind": "tm:asm:policies:behavioral-enforcement:behavioral-enforcementstate",
 "selfLink": ".../policies/ID/behavioral-enforcement?ver=21.1.0",
 "enableBehavioralEnforcement": false,
 "enableBlockingCveSignatures": true,
 "enableBlockingViolations": true,
 "enableBlockingHighAccuracySignatures": true
}

-- GET database-protection: HTTP 200
{
 "kind": "tm:asm:policies:database-protection:database-protectionstate",
 "selfLink": ".../policies/ID/database-protection?ver=21.1.0",
 "databaseProtectionEnabled": false,
 "userSource": "apm"
}

-- GET antivirus: HTTP 200
{
 "kind": "tm:asm:policies:antivirus:policy-antivirusstate",
 "selfLink": ".../policies/ID/antivirus?ver=21.1.0",
 "inspectHttpUploads": false
}

-- GET csrf-protection: HTTP 200
{
 "kind": "tm:asm:policies:csrf-protection:csrf-protectionstate",
 "selfLink": ".../policies/ID/csrf-protection?ver=21.1.0",
 "enabled": false
}

-- GET data-guard: HTTP 200
{
 "kind": "tm:asm:policies:data-guard:data-guardstate",
 "selfLink": ".../policies/ID/data-guard?ver=21.1.0",
 "enforcementMode": "ignore-urls-in-list",
 "enforcementUrls": [],
 "enabled": false
}

-- header, all fields: HTTP 200
{
 "totalPages": 5,
 "pageIndex": 1,
 "selfLink": ".../policies/ID/headers?$top=1&ver=21.1.0",
 "kind": "tm:asm:policies:headers:headercollectionstate",
 "startIndex": 1,
 "itemsPerPage": 1,
 "totalItems": 5,
 "nextLink": ".../policies/ID/headers?$skip=1&$top=1&ver=21.1.0",
 "items": [
  {
   "kind": "tm:asm:policies:headers:headerstate",
   "selfLink": ".../policies/ID/headers/2fKI5lFTlyhQCsJaS9v2Dw?ver=21.1.0",
   "autoDetectBinaryValue": false,
   "allowRepeatedOccurrences": false,
   "id": "2fKI5lFTlyhQCsJaS9v2Dw",
   "mandatory": false,
   "percentDecoding": false,
   "decodeValueAsBase64": "disabled",
   "checkSignatures": true,
   "maskValueInLogs": false,
   "urlNormalization": false,
   "htmlNormalization": false,
   "name": "transfer-encoding",
   "lastUpdateMicros": 0,
   "normalizationViolations": false,
   "signatureOverrides": [],
   "type": "explicit"
  }
 ]
}

-- cookies: HTTP 200
{
 "totalPages": 1,
 "pageIndex": 1,
 "selfLink": ".../policies/ID/cookies?$top=1&ver=21.1.0",
 "kind": "tm:asm:policies:cookies:cookiecollectionstate",
 "startIndex": 1,
 "itemsPerPage": 1,
 "totalItems": 1,
 "items": [
  {
   "stagedSinceDatetime": "2026-12-23T09:25:57Z",
   "createdBy": "GUI",
   "lastLearnedNewEntityDatetime": "2026-12-23T09:25:57Z",
   "accessibleOnlyThroughTheHttpProtocol": false,
   "kind": "tm:asm:policies:cookies:cookiestate",
   "selfLink": ".../policies/ID/cookies/M4na42GvebBMnI5wV_YMxg?ver=21.1.0",
   "securedOverHttpsConnection": true,
   "id": "M4na42GvebBMnI5wV_YMxg",
   "decodeValueAsBase64": "disabled",
   "maskValueInLogs": false,
   "name": "*",
   "insertSameSiteAttribute": "lax",
   "lastUpdateMicros": 1798017957000000.0,
   "enforcementType": "allow",
   "attackSignaturesCheck": true,
   "signatureOverrides": [],
   "type": "wildcard",
   "performStaging": true,
   "wildcardOrder": 1
  }
 ]
}

-- a new header: HTTP 201
{
 "kind": "tm:asm:policies:headers:headerstate",
 "selfLink": ".../policies/ID/headers/i5L5MKOEboIB06SqHDt-gw?ver=21.1.0",
 "autoDetectBinaryValue": false,
 "allowRepeatedOccurrences": true,
 "id": "i5L5MKOEboIB06SqHDt-gw",
 "mandatory": false,
 "percentDecoding": false,
 "decodeValueAsBase64": "disabled",
 "checkSignatures": true,
 "maskValueInLogs": false,
 "urlNormalization": false,
 "htmlNormalization": false,
 "name": "x-labq",
 "lastUpdateMicros": 1798017958000000.0,
 "normalizationViolations": false,
 "signatureOverrides": [],
 "type": "explicit"
}

-- a new cookie: HTTP 201
{
 "stagedSinceDatetime": "1970-01-01T00:00:00Z",
 "createdBy": "GUI",
 "accessibleOnlyThroughTheHttpProtocol": false,
 "kind": "tm:asm:policies:cookies:cookiestate",
 "selfLink": ".../policies/ID/cookies/squUUp_ODSO7ECzXJBa-7g?ver=21.1.0",
 "securedOverHttpsConnection": false,
 "id": "squUUp_ODSO7ECzXJBa-7g",
 "decodeValueAsBase64": "disabled",
 "maskValueInLogs": false,
 "name": "labq",
 "insertSameSiteAttribute": "none",
 "lastUpdateMicros": 1798017958000000.0,
 "enforcementType": "allow",
 "attackSignaturesCheck": true,
 "signatureOverrides": [],
 "type": "explicit",
 "performStaging": false
}

== PATCH behavioral-enforcement {enableBlockingLikelyMaliciousTransactions: False}: HTTP 200  changed: {"enableBlockingLikelyMaliciousTransactions": [true, false]}

== PATCH database-protection {databaseProtectionEnabled: True}: HTTP 200  changed: {"databaseProtectionEnabled": [false, true]}

== PATCH antivirus {inspectHttpUploads: True}: HTTP 200  changed: {"inspectHttpUploads": [false, true]}

== PATCH csrf-protection {enabled: True}: HTTP 200  changed: {"expirationTimeInSeconds": [null, "disabled"], "sslOnly": [null, false], "enabled": [false, true]}

== PATCH headers/i5L5MKOEboIB06SqHDt-gw {autoDetectBinaryValue: True}: HTTP 200  changed: {"autoDetectBinaryValue": [false, true], "lastUpdateMicros": [1798017958000000.0, 1798017959000000.0]}

== PATCH cookies/squUUp_ODSO7ECzXJBa-7g {accessibleOnlyThroughTheHttpProtocol: True}: HTTP 200  changed: {"accessibleOnlyThroughTheHttpProtocol": [false, true], "lastUpdateMicros": [1798017958000000.0, 1798017959000000.0]}

== data-guard is off; only maskData {"maskData": true}: HTTP 200 
   after: {"enforcementMode": "ignore-urls-in-list", "enforcementUrls": [], "enabled": false}

== data-guard off {"enabled": false}: HTTP 200 
   after: {"enforcementMode": "ignore-urls-in-list", "enforcementUrls": [], "enabled": false}

== data-guard is off; both in one request {"enabled": true, "maskData": true}: HTTP 200 
   after: {"lastSsnDigitsToExpose": 4, "fileContentDetection": false, "customPatterns": false, "creditCardNumbers": true, "enforcementUrls": [], "lastCcnDigitsToExpose": 4, "enforcementMode": "ignore-urls-in-list", "usSocialSecurityNumbers": true, "exceptionPatterns": false, "maskData": true, "enabled": true}

== data-guard is on; maskData off {"maskData": false}: HTTP 200 
   after: {"lastSsnDigitsToExpose": 4, "fileContentDetection": false, "customPatterns": false, "creditCardNumbers": true, "enforcementUrls": [], "lastCcnDigitsToExpose": 4, "enforcementMode": "ignore-urls-in-list", "usSocialSecurityNumbers": true, "exceptionPatterns": false, "maskData": false, "enabled": true}

-- GET data-guard while it is on: HTTP 200
{
 "lastSsnDigitsToExpose": 4,
 "fileContentDetection": false,
 "customPatterns": false,
 "creditCardNumbers": true,
 "enforcementUrls": [],
 "lastCcnDigitsToExpose": 4,
 "kind": "tm:asm:policies:data-guard:data-guardstate",
 "selfLink": ".../policies/ID/data-guard?ver=21.1.0",
 "enforcementMode": "ignore-urls-in-list",
 "usSocialSecurityNumbers": true,
 "exceptionPatterns": false,
 "maskData": false,
 "enabled": true
}

== data-guard off again {"enabled": false}: HTTP 200 
   after: {"enforcementMode": "ignore-urls-in-list", "enforcementUrls": [], "enabled": false}

== data-guard is off; both, false {"enabled": true, "maskData": false}: HTTP 200 
   after: {"lastSsnDigitsToExpose": 4, "fileContentDetection": false, "customPatterns": false, "creditCardNumbers": true, "enforcementUrls": [], "lastCcnDigitsToExpose": 4, "enforcementMode": "ignore-urls-in-list", "usSocialSecurityNumbers": true, "exceptionPatterns": false, "maskData": false, "enabled": true}

== maximumHttpHeaderLength 'any': HTTP 200  now 'any'

== maximumHttpHeaderLength 'none': HTTP 400 {"code": 400, "message": "Could not parse/validate the Policy Header Settings 'Policy Header Settings'.  Field value for maximumHttpHeaderLength must be an integer.", "referer": "[address]", "restOperationId": 665581, "kind": ":resterrorresponse"} now 'any'

== maximumHttpHeaderLength 0: HTTP 400 {"code": 400, "message": "Could not parse/validate the Policy Header Settings 'Policy Header Settings'.  Illegal field value for http_len - 0, must be an \"any\"", "referer": "[address]", "restOperationId": 666745, "kind": ":resterrorresponse"} now 'any'

== maximumHttpHeaderLength -1: HTTP 400 {"code": 400, "message": "Could not update the Policy Header Settings 'Policy Header Settings'.  Failed validating value '-1' for maximumHttpHeaderLength: The value contains an illegal character (\"-\")", "referer": "[address]", "restOperationId": 667497, "kind": ":resterrorresponse"} now 'any'

== maximumHttpHeaderLength 8192: HTTP 200  now '8192'

== maximumHttpHeaderLength '8192': HTTP 200  now '8192'

== maximumHttpHeaderLength 65536: HTTP 200  now '65536'

== maximumHttpHeaderLength None: HTTP 200  now 'any'

cleanup 200
left: []
```
