# LAB-91: raw replies of WAF settings

Read on 2026-12-23 from lab3, BIG-IP 21.1.0.4 build 0.0.3, over REST as an administrator. The policy was a new one from the template `POLICY_TEMPLATE_FUNDAMENTAL` with one URL, one WebSocket URL, one parameter, one login page and one brute force rule added. It was deleted after the test. Object ids are replaced with `ID`.

## A change of one value of `autoApply`

A PATCH of one value keeps the other values, and changes no other field of `policy-builder`. Details:

- `frequency` accepts `real-time`, `scheduled` and `never`. `hourly`, `daily` and `disabled` are refused with HTTP 400.
- With `real-time` and `never` the device shows only `frequency`. A PATCH of `applyAtAllTimes` or `startTime` then gives HTTP 200, but changes nothing. A client must read the value again.
- A change to `real-time` and back to `scheduled` loses the days and times. The device starts with `applyOnAllDays: true` and `applyAtAllTimes: true`.
- `startTime` and `endTime` use `HH:MM`. They are not in the reply while `applyAtAllTimes` is true, and a change of `applyAtAllTimes` to true removes them from the reply.
- The days are `applyOnMondays` to `applyOnSundays`, and `applyOnAllDays`.

## `urls`

HTTP 200.

```json
{
 "kind": "tm:asm:policies:urls:urlcollectionstate",
 "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/urls?ver=21.1.0&$filter=name%20eq%20%27%2Flabq%27",
 "totalItems": 1,
 "items": [
  {
   "protocol": "https",
   "createdBy": "GUI",
   "dynamicFlows": [],
   "html5CrossOriginRequestsEnforcement": {
    "enforcementMode": "disabled"
   },
   "disallowFileUploadOfExecutables": false,
   "kind": "tm:asm:policies:urls:urlstate",
   "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/urls/ID?ver=21.1.0",
   "inClassification": false,
   "methodsOverrideOnUrlCheck": false,
   "method": "*",
   "id": "ID",
   "mandatoryBody": false,
   "isAllowed": true,
   "flowsToThisUrlCheck": false,
   "name": "/labq",
   "lastUpdateMicros": 1798001635000000.0,
   "description": "",
   "parameterReference": {
    "link": "https://localhost/mgmt/tm/asm/policies/ID/urls/ID/parameters?ver=21.1.0",
    "isSubCollection": true
   },
   "attackSignaturesCheck": true,
   "signatureOverrides": [],
   "clickjackingProtection": false,
   "type": "explicit",
   "performStaging": false,
   "urlContentProfiles": [
    {
     "headerValue": "*",
     "headerName": "*",
     "headerOrder": "default",
     "type": "apply-value-and-content-signatures",
     "decodeValueAsBase64": "disabled"
    },
    {
     "headerValue": "*form*",
     "headerName": "Content-Type",
     "headerOrder": "1",
     "type": "form-data",
     "decodeValueAsBase64": "disabled"
    },
    {
     "contentProfileReference": {
      "link": "https://localhost/mgmt/tm/asm/policies/ID/json-profiles/ID?ver=21.1.0",
      "name": "Default"
     },
     "headerValue": "*json*",
     "headerName": "Content-Type",
     "headerOrder": "2",
     "type": "json",
     "decodeValueAsBase64": "disabled"
    },
    {
     "contentProfileReference": {
      "link": "https://localhost/mgmt/tm/asm/policies/ID/xml-profiles/ID?ver=21.1.0",
      "name": "Default"
     },
     "headerValue": "*xml*",
     "headerName": "Content-Type",
     "headerOrder": "3",
     "type": "xml",
     "decodeValueAsBase64": "disabled"
    }
   ]
  }
 ]
}
```

## `websocket-urls`

HTTP 200.

```json
{
 "kind": "tm:asm:policies:websocket-urls:websocket-urlcollectionstate",
 "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/websocket-urls?ver=21.1.0&$filter=name%20eq%20%27%2Flabqws%27",
 "totalItems": 1,
 "items": [
  {
   "protocol": "wss",
   "checkMessageFrameMaxCount": true,
   "plainTextProfileReference": {
    "link": "https://localhost/mgmt/tm/asm/policies/ID/plain-text-profiles/ID?ver=21.1.0",
    "name": "Default"
   },
   "allowTextMessage": true,
   "createdBy": "GUI",
   "messageFrameMaxCount": 100,
   "html5CrossOriginRequestsEnforcement": {
    "enforcementMode": "disabled"
   },
   "allowJsonMessage": false,
   "kind": "tm:asm:policies:websocket-urls:websocket-urlstate",
   "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/websocket-urls/ID?ver=21.1.0",
   "inClassification": false,
   "id": "ID",
   "isAllowed": true,
   "messageFrameMaxSize": 10000,
   "name": "/labqws",
   "lastUpdateMicros": 1798001635000000.0,
   "description": "",
   "allowBinaryMessage": false,
   "checkMessageFrameMaxSize": true,
   "attackSignaturesCheck": true,
   "unsupportedExtensions": "remove",
   "signatureOverrides": [],
   "type": "explicit",
   "performStaging": false,
   "checkPayload": true
  }
 ]
}
```

## `parameters`

HTTP 200.

```json
{
 "kind": "tm:asm:policies:parameters:parametercollectionstate",
 "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/parameters?ver=21.1.0&$filter=name%20eq%20%27labqp%27",
 "totalItems": 1,
 "items": [
  {
   "dataType": "alpha-numeric",
   "createdBy": "GUI",
   "sensitiveParameter": false,
   "parameterLocation": "any",
   "valueType": "user-input",
   "kind": "tm:asm:policies:parameters:parameterstate",
   "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/parameters/ID?ver=21.1.0",
   "inClassification": false,
   "checkMinValueLength": false,
   "isCookie": false,
   "mandatory": false,
   "metacharsOnParameterValueCheck": false,
   "id": "ID",
   "decodeValueAsBase64": "enabled",
   "allowEmptyValue": true,
   "checkMaxValueLength": false,
   "name": "labqp",
   "lastUpdateMicros": 1798001635000000.0,
   "isReferenced": false,
   "isHeader": false,
   "parameterEnumValues": [],
   "attackSignaturesCheck": true,
   "level": "global",
   "allowRepeatedParameterName": true,
   "signatureOverrides": [],
   "type": "explicit",
   "performStaging": false,
   "enableRegularExpression": false
  }
 ]
}
```

## `general`

HTTP 200.

```json
{
 "enableEventCorrelation": true,
 "maskCreditCardNumbersInRequest": true,
 "enforcementReadinessPeriod": 7,
 "allowedResponseCodes": [
  400,
  401,
  404,
  407,
  417,
  503
 ],
 "customXffHeaders": [],
 "pathParameterHandling": "as-parameters",
 "kind": "tm:asm:policies:general:generalstate",
 "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/general?ver=21.1.0",
 "triggerAsmIruleEvent": "disabled",
 "trustXff": false,
 "useDynamicSessionIdInUrl": false
}
```

## `policy-builder`

HTTP 200.

```json
{
 "responseStatusCodes": [
  "1xx",
  "3xx",
  "2xx"
 ],
 "learningMode": "automatic",
 "untrustedTrafficSiteChangeTracking": {
  "maxDaysBetweenSamples": 7,
  "minMinutesBetweenSamples": 20,
  "differentSources": 10
 },
 "kind": "tm:asm:policies:policy-builder:policy-builderstate",
 "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/policy-builder?ver=21.1.0",
 "inactiveEntityInactivityDurationInDays": 90,
 "autoApply": {
  "frequency": "real-time"
 },
 "learnInactiveEntities": true,
 "enableTrustedTrafficSiteChangeTracking": true,
 "trustedTrafficLoosen": {
  "maxDaysBetweenSamples": 7,
  "differentSources": 1,
  "minHoursBetweenSamples": 0
 },
 "trafficTighten": {
  "minDaysBetweenSamples": 1,
  "totalRequests": 15000,
  "maxModificationSuggestionScore": 50
 },
 "learnOnlyFromNonBotTraffic": true,
 "trustedTrafficSiteChangeTracking": {
  "maxDaysBetweenSamples": 7,
  "minMinutesBetweenSamples": 0,
  "differentSources": 1
 },
 "trustAllIps": false,
 "fullyAutomatic": true,
 "learnFromResponses": false,
 "enableUntrustedTrafficSiteChangeTracking": true,
 "untrustedTrafficLoosen": {
  "maxDaysBetweenSamples": 7,
  "minHoursBetweenSamples": 1,
  "differentSources": 20
 },
 "enableFullPolicyInspection": true
}
```

## `header-settings`

HTTP 200.

```json
{
 "kind": "tm:asm:policies:header-settings:header-settingsstate",
 "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/header-settings?ver=21.1.0",
 "maximumHttpHeaderLength": "8192"
}
```

## `cookie-settings`

HTTP 200.

```json
{
 "kind": "tm:asm:policies:cookie-settings:cookie-settingsstate",
 "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/cookie-settings?ver=21.1.0",
 "maximumCookieHeaderLength": "8192"
}
```

## `signature-settings`

HTTP 200.

```json
{
 "kind": "tm:asm:policies:signature-settings:signature-settingstate",
 "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/signature-settings?ver=21.1.0",
 "signatureStaging": true,
 "placeSignaturesInStaging": true,
 "attackSignatureFalsePositiveMode": "disabled",
 "minimumAccuracyForAutoAddedSignatures": "medium"
}
```

## `data-guard`

HTTP 200.

```json
{
 "kind": "tm:asm:policies:data-guard:data-guardstate",
 "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/data-guard?ver=21.1.0",
 "enforcementMode": "ignore-urls-in-list",
 "enforcementUrls": [],
 "enabled": false
}
```

## `brute-force-attack-preventions`

HTTP 200.

```json
{
 "kind": "tm:asm:policies:brute-force-attack-preventions:brute-force-attack-preventioncollectionstate",
 "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/brute-force-attack-preventions?ver=21.1.0",
 "totalItems": 2,
 "items": [
  {
   "loginAttemptsFromTheSameUser": {
    "threshold": 3,
    "action": "alarm-and-captcha",
    "enabled": true
   },
   "loginAttemptsFromTheSameDeviceId": {
    "threshold": 3,
    "action": "alarm-and-captcha",
    "enabled": false
   },
   "clientSideIntegrityBypassCriteria": {
    "threshold": 3,
    "action": "alarm-and-captcha",
    "enabled": true
   },
   "leakedCredentialsCriteria": {
    "action": "alarm-and-blocking-page",
    "enabled": false
   },
   "kind": "tm:asm:policies:brute-force-attack-preventions:brute-force-attack-preventionstate",
   "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/brute-force-attack-preventions/ID?ver=21.1.0",
   "preventionDuration": "3600",
   "detectionCriteria": {
    "detectDistributedBruteForceAttack": true,
    "credentialsStuffingMatchesReached": 100,
    "failedLoginAttemptsRateReached": 100,
    "action": "alarm-and-captcha",
    "detectCredentialsStuffingAttack": true
   },
   "urlReference": {
    "link": "https://localhost/mgmt/tm/asm/policies/ID/urls/ID?ver=21.1.0",
    "protocol": "https",
    "name": "/labq",
    "method": "*",
    "type": "explicit"
   },
   "measurementPeriod": 900,
   "id": "ID",
   "loginAttemptsFromTheSameIp": {
    "threshold": 20,
    "action": "alarm-and-captcha",
    "enabled": true
   },
   "lastUpdateMicros": 1798001635000000.0,
   "sourceBasedProtectionDetectionPeriod": 3600,
   "reEnableLoginAfter": 3600,
   "captchaBypassCriteria": {
    "threshold": 5,
    "action": "alarm-and-drop",
    "enabled": true
   }
  },
  {
   "loginAttemptsFromTheSameUser": {
    "threshold": 3,
    "action": "alarm-and-captcha",
    "enabled": true
   },
   "loginAttemptsFromTheSameDeviceId": {
    "threshold": 3,
    "action": "alarm-and-captcha",
    "enabled": false
   },
   "clientSideIntegrityBypassCriteria": {
    "threshold": 3,
    "action": "alarm-and-captcha",
    "enabled": true
   },
   "leakedCredentialsCriteria": {
    "action": "alarm-and-blocking-page",
    "enabled": false
   },
   "kind": "tm:asm:policies:brute-force-attack-preventions:brute-force-attack-preventionstate",
   "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/brute-force-attack-preventions/ID?ver=21.1.0",
   "preventionDuration": "3600",
   "detectionCriteria": {
    "detectDistributedBruteForceAttack": true,
    "credentialsStuffingMatchesReached": 100,
    "failedLoginAttemptsRateReached": 100,
    "action": "alarm-and-captcha",
    "detectCredentialsStuffingAttack": true
   },
   "measurementPeriod": 900,
   "id": "ID",
   "loginAttemptsFromTheSameIp": {
    "threshold": 20,
    "action": "alarm-and-captcha",
    "enabled": true
   },
   "lastUpdateMicros": 1797986458000000.0,
   "sourceBasedProtectionDetectionPeriod": 3600,
   "reEnableLoginAfter": 3600,
   "captchaBypassCriteria": {
    "threshold": 5,
    "action": "alarm-and-drop",
    "enabled": true
   },
   "bruteForceProtectionForAllLoginPages": false
  }
 ]
}
```

## `login-pages`

HTTP 200.

```json
{
 "kind": "tm:asm:policies:login-pages:login-pagecollectionstate",
 "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/login-pages?ver=21.1.0",
 "totalItems": 1,
 "items": [
  {
   "usernameParameterName": "u",
   "authenticationType": "form",
   "lastUpdateMicros": 1798001635000000.0,
   "isReferenced": true,
   "kind": "tm:asm:policies:login-pages:login-pagestate",
   "selfLink": "https://localhost/mgmt/tm/asm/policies/ID/login-pages/ID?ver=21.1.0",
   "accessValidation": {
    "headerContainsMatchCondition": "exact",
    "cookieContains": "",
    "responseContains": "ok",
    "responseHttpStatus": "",
    "headerContains": "",
    "responseOmits": "",
    "headerOmits": "",
    "responseHttpStatusOmits": [],
    "parameterContains": "",
    "headerOmitsMatchCondition": "exact"
   },
   "urlReference": {
    "link": "https://localhost/mgmt/tm/asm/policies/ID/urls/ID?ver=21.1.0",
    "protocol": "https",
    "name": "/labq",
    "method": "*",
    "type": "explicit"
   },
   "id": "ID",
   "passwordParameterName": "p"
  }
 ]
}
```
