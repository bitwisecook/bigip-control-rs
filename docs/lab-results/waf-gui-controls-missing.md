# WAF controls with no field in the catalogue

From LAB-45: the page templates of BIG-IP VE 21.1.0.4 build 0.0.3, 2026-12-23. Controls of lists, filters and dialogs that only work on the page are left out. The name of a control in the newer pages is its model, which follows the REST field name.

## access-profile-modal (12)

`accessProfile.description`, `accessProfile.enforceMaximumLength`, `accessProfile.enforceValidityPeriod`, `accessProfile.location.in`, `accessProfile.location.name`, `accessProfile.maximumLength`, `accessProfile.name`, `accessProfile.usernameExtraction.claimPropertyName`, `accessProfile.usernameExtraction.enabled`, `accessProfile.usernameExtraction.isMandatory`, `accessProfile.verifyDigitalSignature`, `state.selectedKeyContents`

## bf-login-page-modal (28)

`loginPage.bruteForceProtectionForAllLoginPages`, `loginPage.captchaBypassCriteria.action`, `loginPage.captchaBypassCriteria.enabled`, `loginPage.captchaBypassCriteria.threshold`, `loginPage.clientSideIntegrityBypassCriteria.action`, `loginPage.clientSideIntegrityBypassCriteria.enabled`, `loginPage.clientSideIntegrityBypassCriteria.threshold`, `loginPage.detectionCriteria.action`, `loginPage.detectionCriteria.credentialsStuffingMatchesReached`, `loginPage.detectionCriteria.detectCredentialsStuffingAttack`, `loginPage.detectionCriteria.detectDistributedBruteForceAttack`, `loginPage.detectionCriteria.failedLoginAttemptsRateReached`, `loginPage.leakedCredentialsCriteria.action`, `loginPage.leakedCredentialsCriteria.enabled`, `loginPage.loginAttemptsFromTheSameDeviceId.action`, `loginPage.loginAttemptsFromTheSameDeviceId.enabled`, `loginPage.loginAttemptsFromTheSameDeviceId.threshold`, `loginPage.loginAttemptsFromTheSameIp.action`, `loginPage.loginAttemptsFromTheSameIp.enabled`, `loginPage.loginAttemptsFromTheSameIp.threshold`, `loginPage.loginAttemptsFromTheSameUser.action`, `loginPage.loginAttemptsFromTheSameUser.enabled`, `loginPage.loginAttemptsFromTheSameUser.threshold`, `loginPage.measurementPeriod`, `loginPage.preventionDuration`, `loginPage.reEnableLoginAfter`, `loginPage.sourceBasedProtectionDetectionPeriod`, `loginPage.urlReference`

## clone-policy-modal (3)

`newPolicy.name`, `newPolicy.parentPolicy.id`, `newPolicy.retainInheritanceSettings`

## cookie-modal (2)

`cookie.decodeValueAsBase64`, `cookie.maskValueInLogs`

## createPolicy (8)

`newPolicy.general.enforcementReadinessPeriod`, `newPolicy.name`, `newPolicy['behavioral-enforcement'].enableBehavioralEnforcement`, `newPolicy['policy-builder'].fullyAutomatic`, `newPolicy['policy-builder'].learningMode`, `newPolicy['signature-settings'].minimumAccuracyForAutoAddedSignatures`, `newPolicy['signature-settings'].signatureStaging`, `selectedServerTechnologies`

## csrf-url-modal (5)

`csrfParameterInput`, `csrfUrl.enforcementAction`, `csrfUrl.method`, `csrfUrl.requiredParameters`, `csrfUrl.url`

## csrfProtectionForm (3)

`csrf.config.enabled`, `csrf.config.expirationTimeInSeconds`, `csrf.config.sslOnly`

## dataGuardForm (17)

`addDataGuardUrlInput`, `addPatternInput_custom`, `addPatternInput_exception`, `dataGuard.creditCardNumbers`, `dataGuard.customPatterns`, `dataGuard.enabled`, `dataGuard.enforcementMode`, `dataGuard.exceptionPatterns`, `dataGuard.fileContentDetection`, `dataGuard.fileContentDetectionFormatReferences`, `dataGuard.firstCustomCharactersToExpose`, `dataGuard.lastCcnDigitsToExpose`, `dataGuard.lastCustomCharactersToExpose`, `dataGuard.lastSsnDigitsToExpose`, `dataGuard.maskData`, `dataGuard.usSocialSecurityNumbers`, `nonExistingModel1`

## generalSettings (36)

`addAllowedResponseCodeInput`, `addCustomXffHeaderInput`, `allowedGeolocations`, `antivirusXmlProfiles`, `disallowedGeolocations`, `policy.antivirus.inspectHttpUploads`, `policy.general.dynamicSessionIdDescription`, `policy.general.dynamicSessionIdInUrl`, `policy.general.enableEventCorrelation`, `policy.general.enforcementReadinessPeriod`, `policy.general.maskCreditCardNumbersInRequest`, `policy.general.pathParameterHandling`, `policy.general.triggerAsmIruleEvent`, `policy.general.trustXff`, `policy.general.useDynamicSessionIdInUrl`, `policy.serverTechnologies`, `policy['behavioral-enforcement'].enableBehavioralEnforcement`, `policy['cookie-settings'].maximumCookieHeaderLength`, `policy['database-protection'].databaseProtectionEnabled`, `policy['database-protection'].userSource`, `policy['header-settings'].maximumHttpHeaderLength`, `policy['policy-builder'].autoApply.applyAtAllTimes`, `policy['policy-builder'].autoApply.applyOnAllDays`, `policy['policy-builder'].autoApply.applyOnFridays`, `policy['policy-builder'].autoApply.applyOnMondays`, `policy['policy-builder'].autoApply.applyOnSaturdays`, `policy['policy-builder'].autoApply.applyOnSundays`, `policy['policy-builder'].autoApply.applyOnThursdays`, `policy['policy-builder'].autoApply.applyOnTuesdays`, `policy['policy-builder'].autoApply.applyOnWednesdays`, `policy['policy-builder'].autoApply.endTime`, `policy['policy-builder'].autoApply.frequency`, `policy['policy-builder'].autoApply.startTime`, `policy['policy-builder'].fullyAutomatic`, `policy['policy-builder'].learningMode`, `nonExistingModel`

## http-header-modal (6)

`httpHeader.autoDetectBinaryValue`, `httpHeader.decodeValueAsBase64`, `httpHeader.htmlNormalization`, `httpHeader.normalizationViolations`, `httpHeader.percentDecoding`, `httpHeader.urlNormalization`

## import-policy-modal (6)

`importSettings.importType`, `importSettings.retainInheritanceSettings`, `importSettings.selectedParentPolicyFullPath`, `importSettings.selectedReplacePolicy`, `newPolicy.description`, `newPolicy.name`

## inheritanceSettings (1)

`section.comment`

## inheritedPoliciesList (1)

`child.comment`

## ip-address-exception-modal (9)

`ipAddressException.blockRequests`, `ipAddressException.description`, `ipAddressException.ignoreAnomalies`, `ipAddressException.ignoreIpReputation`, `ipAddressException.ipAddress`, `ipAddressException.ipMask`, `ipAddressException.neverLearnRequests`, `ipAddressException.neverLogRequests`, `ipAddressException.trustedByPolicyBuilder`

## ipIntelligence (5)

`ipIntelligenceData.enabled`, `leftTableSelectAlarmAll`, `leftTableSelectBlockAll`, `categoryObj.alarm`, `categoryObj.block`

## login-page-modal (19)

`displayConfig.nonExistentModelValue1`, `displayConfig.nonExistentModelValue2`, `displayConfig.responseHttpStatusOmits`, `loginPage.accessValidation.cookieContains`, `loginPage.accessValidation.headerContains`, `loginPage.accessValidation.headerContainsMatchCondition`, `loginPage.accessValidation.headerOmits`, `loginPage.accessValidation.headerOmitsMatchCondition`, `loginPage.accessValidation.parameterContains`, `loginPage.accessValidation.responseContains`, `loginPage.accessValidation.responseHttpStatus`, `loginPage.accessValidation.responseOmits`, `loginPage.authenticationType`, `loginPage.passwordParameterName`, `loginPage.passwordRegex`, `loginPage.urlReference.jsonProfile`, `loginPage.usernameParameterName`, `loginPage.usernameRegex`, `condition.value`

## logout-page-modal (3)

`displayConfig.nonExistentModelValue`, `logoutPage.requestContains`, `logoutPage.requestOmits`

## microservice-properties-modal (18)

`microservice.description`, `microservice.enforcementMode`, `microservice.hostName`, `microservice.hostNameType`, `microservice.urlName`, `microservice.urlType`, `microservice.wildcardUrlIncludesSlash`, `subViol.enabled`, `subViol.isOverriden`, `subViol.learn`, `subViol.maxCookies`, `subViol.maxDecodingPasses`, `subViol.maxHeaders`, `subViol.maxParams`, `violation.alarm`, `violation.block`, `violation.isOverriden`, `violation.learn`

## pl_object_details (68)

`access_profile`, `allow_credentials`, `allow_credentials_replace_with`, `allowed_headers`, `allowed_headers_list[]`, `allowed_headers_new`, `allowed_methods`, `allowed_methods_list[]`, `allowed_origins`, `app_id`, `available_methods_list[]`, `check_flow`, `clickjacking_from`, `clickjacking_type`, `cookie_change`, `cors_enforcement_mode`, `decode_base64`, `entry_point`, `explicit`, `exposed_headers`, `exposed_headers_list[]`, `exposed_headers_new`, `flag`, `flag_header_profiles`, `flag_origins`, `flg_disallow_file_upload_of_executables`, `flg_graphql_endpoint`, `flg_mandatory_body`, `flg_nav_param`, `flg_positional_parameters`, `flg_wildcard_includes_slash`, `graphql_profile`, `graphql_profile_default`, `gwt_profile`, `gwt_profile_default`, `header_name`, `header_value`, `is_referer`, `json_profile`, `json_profile_default`, `max_age`, `max_age_select`, `meta`, `metachars_select`, `method_name`, `method_state['+ method_name +']`, `nav_param`, `nav_param_value`, `origin['+origin_id+']`, `origin_include_subdomains`, `origin_name`, `origin_port`, `origin_port_select`, `origin_protocol`, `override_methods`, `override_methods_flag`, `override_methods_row_'+getSafeTextForHtml(method_name)+'`, `override_methods_select`, `param_name_input`, `param_name_list`, `profile_type`, `profile_type_default`, `row['+rowUniqueId+']`, `segment_type`, `uri`, `user_config_level`, `xml_profile`, `xml_profile_default`

## pl_param_details (13)

`entry_point`, `flg_mandatory`, `flowMethod`, `from_method_name`, `from_object_name`, `from_object_protocol`, `key_input_type`, `object_method_name`, `object_name`, `object_protocol`, `to_method_name`, `to_object_name`, `to_object_protocol`

## pl_websocket_url_properties (32)

`check_negsig`, `cors_enforcement_mode`, `description`, `explicit`, `flag`, `flag_origins`, `flg_check_payload`, `flg_is_staging`, `flg_websocket_message_format_binary`, `flg_websocket_message_format_json`, `flg_websocket_message_format_text`, `flg_wildcard_includes_slash`, `json_profile_websockets`, `message_max_binary_size`, `message_max_binary_size_radio`, `message_max_frame_size`, `message_max_frame_size_radio`, `message_max_frames`, `message_max_frames_radio`, `meta`, `metachars_select`, `origin['+origin_id+']`, `origin_include_subdomains`, `origin_name`, `origin_port`, `origin_port_select`, `origin_protocol`, `plain_text_profile_websockets`, `protocol`, `user_config_level`, `websocket_extension`, `websocket_url_name`

## policiesList (1)

`policy.checked`

## policyMenuNavOnly (1)

`activePolicy`

## redirectionProtectionForm (3)

`newDomain.domainName`, `newDomain.includeSubdomains`, `redirectionProtection.redirectionProtectionEnabled`

## response-pages (17)

`ajaxObject.ajaxEnabled`, `deceptionObj.enableResponsePageByAttackType`, `display.codes[item.code]`, `searchResponseCode`, `selectedServerResponse`, `userSelectedCodes`, `deceptionItem.responseBody`, `deceptionItem.responseHeaders`, `deceptionItem.responseStatusCode`, `pageObj.ajaxActionType`, `pageObj.ajaxCustomContent`, `pageObj.ajaxPopupMessage`, `pageObj.ajaxRedirectUrl`, `pageObj.responseActionType`, `pageObj.responseContent`, `pageObj.responseHeader`, `pageObj.responseRedirectUrl`

## sessionsAndLogins (2)

`addAuthenticatedUrlInput`, `sal.loginEnforcement.expirationTimePeriod`

## signature-details-modal (14)

`displayConfig.ruleEditMode`, `displayConfig.signatureType`, `signature.accuracy`, `signature.attackType`, `signature.description`, `signature.name`, `signature.risk`, `signature.rule`, `signature.systems`, `signature.tag`, `k.comparison`, `k.context`, `k.matchCase`, `k.value`

## signature-overrides (1)

`featureFlag`

## signature-set-details-modal (12)

`displaySelectedTagObj`, `signatureSet.assignToPolicyByDefault`, `signatureSet.defaultAlarm`, `signatureSet.defaultBlock`, `signatureSet.defaultLearn`, `signatureSet.name`, `signatureSet.systems`, `signatureSet.type`, `signatureSetSearch.nameOrId`, `signatureSetSearch.referenceType`, `signatureSetSearch.referenceValue`, `signatureSetSearch.scope`

## ssrf-host-modal (1)

`ssrfHost.action`

## url-editor (2)

`displayConfig.nonExistentModelValue`, `urlNameForTypeAhead`

## webhook-modal (5)

`webhookModalConfig.body`, `webhookModalConfig.contentType`, `webhookModalConfig.name`, `webhookModalConfig.triggerEvent`, `webhookModalConfig.url`
