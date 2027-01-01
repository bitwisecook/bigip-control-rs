/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The functions of the native module, on its object `adaptor`, and the hub of the environment.
 */

static bool adaptor_init(napi_env env, napi_value exports) {
    hub *self = calloc(1, sizeof *self);
    if (self == NULL) return false;
    pthread_mutex_init(&self->lock, NULL);
    pthread_cond_init(&self->changed, NULL);
    self->refs = 2; /* the environment and the wake */
    napi_value name;
    if (napi_create_string_utf8(env, "bigip-control queue", NAPI_AUTO_LENGTH, &name) != napi_ok ||
        napi_create_threadsafe_function(env, NULL, NULL, name, 0, 1, self, wake_closed, self, drain, &self->wake) !=
            napi_ok) {
        free(self);
        return false;
    }
    napi_unref_threadsafe_function(env, self->wake);
    if (napi_set_instance_data(env, self, hub_closed, NULL) != napi_ok) {
        hub_release(self);
        return false;
    }
    static const struct {
        const char *name;
        napi_callback function;
    } functions[] = {
        {"logOpen", log_open}, {"logPush", log_push}, {"logInterrupted", log_interrupted},
        {"adaptorOpen", adaptor_open}, {"adaptorDevice", adaptor_device}, {"adaptorRun", adaptor_run},
        {"adaptorRunForRequest", adaptor_run_for_request}, {"adaptorRecover", adaptor_recover}, {"invoke", invoke}, {"driverInvoke", driver_invoke},
        {"driverRrdHistory", driver_rrd_history},
        {"deviceRrdArchive", device_rrd_archive},
        {"adaptorWorkloadAssociations", adaptor_workload_associations},
        {"slotRrdAnswer", slot_rrd_answer},
        {"driversInvoke", drivers_invoke}, {"deviceKey", device_key}, {"deviceLoad", device_load},
        {"deviceLoadKept", device_load_kept}, {"deviceNames", device_names},
        {"deviceCaches", device_caches}, {"deviceClearCaches", device_clear_caches}, {"deviceStatistics", device_statistics},
        {"devicePersistenceCount", device_persistence_count},
        {"deviceDownloadEncryptedUCS", device_download_encrypted_ucs},
        {"deviceTransaction", device_transaction}, {"deviceDraft", device_draft},
        {"deviceWorkloadStatus", device_workload_status},
        {"deviceBaseline", device_baseline},
        {"deviceRestore", device_restore}, {"deviceAdopt", device_adopt},
        {"deviceClaims", device_claims}, {"deviceRelinquish", device_relinquish}, {"txSetOwner", tx_set_owner},
        {"deviceFastRender", device_fast_render}, {"deviceFastDraft", device_fast_draft},
        {"txTenantReviews", tx_tenant_reviews}, {"runTemporaryFiles", run_temporary_files},
        {"txSet", tx_set},
        {"txClear", tx_clear}, {"txPending", tx_pending}, {"txAdd", tx_add}, {"txDelete", tx_delete},
        {"txActivation", tx_activation},
        {"txConverge", tx_converge}, {"txSecret", tx_secret}, {"txStored", tx_stored}, {"txPreview", tx_preview},
        {"txCheck", tx_check}, {"txRun", tx_run}, {"txLoad", tx_load}, {"txCompare", tx_compare}, {"txQualify", tx_qualify},
        {"txFindRun", tx_find_run}, {"txSubmit", tx_submit}, {"txCommit", tx_commit}, {"txPrepare", tx_prepare},
        {"txSetHoldLimit", tx_set_hold_limit}, {"preparedCommit", prepared_commit}, {"preparedStop", prepared_stop},
        {"runStatus", run_status},
        {"runOutcome", run_outcome}, {"runStop", run_stop}, {"runReview", run_review}, {"runClose", run_close},
        {"outcomeRevert", outcome_revert},
        {"outcomeRun", outcome_run}, {"txAcceptIrreversible", tx_accept_irreversible},
        {"txForbidIrreversible", tx_forbid_irreversible}, {"outcomeAcceptIrreversible", outcome_accept_irreversible},
        {"outcomeForbidIrreversible", outcome_forbid_irreversible}, {"txAcceptOrdered", tx_accept_ordered},
        {"outcomeAcceptOrdered", outcome_accept_ordered}, {"close", close_handle},
        {"slotAssociationAnswer", slot_association_answer},
        {"slotAnswer", slot_answer}, {"slotSecret", slot_secret}, {"slotStaged", slot_staged}, {"slotFail", slot_fail},
        {"slotPending", slot_pending}, {"fixturePool", fixture_pool}, {"fixtureVerified", fixture_verified},
        {"fixtureAddMonitor", fixture_add_monitor}, {"fixtureRatio", fixture_ratio},
        {"fixtureHasPassword", fixture_has_password}, {"fixtureCounts", fixture_counts},
        {"fixtureAddPortal", fixture_add_portal}, {"fixtureServe", fixture_serve},
        {"fixtureVirtualProfiles", fixture_virtual_profiles}, {"fixtureLocks", fixture_locks},
        {"fixtureAnswer", fixture_answer}, {"callNew", call_new}, {"callId", call_id}, {"callCancel", call_cancel},
        {"inventorySnapshot", inventory_snapshot}, {"inventoryInfo", inventory_info},
        {"inventorySet", inventory_set}, {"inventoryRefresh", inventory_refresh},
        {"inventoryCurrent", inventory_current}, {"inventoryProjection", inventory_projection},
        {"inventoryView", inventory_view}, {"inventoryLink", inventory_link},
        {"inventoryScan", inventory_scan}, {"inventorySearch", inventory_search},
        {"inventoryCoverage", inventory_coverage},
        {"inventorySharesRevision", inventory_shares_revision}, {"inventoryPage", inventory_page},
        {"viewLinks", view_links}, {"viewUsers", view_users}, {"viewCheckField", view_check_field},
        {"viewCheckKind", view_check_kind}, {"viewCheckObject", view_check_object},
        {"viewIsPair", view_is_pair}, {"viewVariable", view_variable},
        {"verifyTLSRollout", verify_tls_rollout}, {"probeTLSHandshake", probe_tls_handshake},
        {"inspectTLSHandshake", inspect_tls_handshake}, {"endTLSInspection", end_tls_inspection},
        {"tlsInspectionIO", tls_inspection_io},
        {"observeTLSServing", observe_tls_serving}, {"finishTLSServing", finish_tls_serving},
        {"tlsServingTrustRevision", tls_serving_trust_revision},
        {"observeHTTP", observe_http},
        {"viewCertificateFindings", view_certificate_findings}, {"viewSslProfileFindings", view_ssl_profile_findings},
        {"viewCertificateExpiry", view_certificate_expiry}, {"viewCheckKind", view_check_kind}, {"viewIsPair", view_is_pair}, {"viewVariable", view_variable},
        {"viewVariableRange", view_variable_range}, {"declaredView", declared_view},
        {"viewDeclared", view_declared}, {"documentView", document_view},
        {"viewDocumentObject", view_document_object}, {"viewCheckParts", view_check_parts}, {"interfaceModule", interface_module}, {"errorFromRecord", error_from_record},
    };
    napi_value adaptor;
    if (napi_create_object(env, &adaptor) != napi_ok) return false;
    for (size_t i = 0; i < sizeof functions / sizeof functions[0]; ++i) {
        napi_value function;
        if (napi_create_function(env, functions[i].name, NAPI_AUTO_LENGTH, functions[i].function, NULL, &function) !=
                napi_ok ||
            napi_set_named_property(env, adaptor, functions[i].name, function) != napi_ok) {
            return false;
        }
    }
    // The version is 0 if the module and its library do not agree.
    napi_value version;
    const uint32_t abi = bigip_abi_version() == BIGIP_ABI_VERSION ? BIGIP_ABI_VERSION : 0;
    return napi_create_uint32(env, abi, &version) == napi_ok &&
           napi_set_named_property(env, exports, "abiVersion", version) == napi_ok &&
           napi_set_named_property(env, exports, "adaptor", adaptor) == napi_ok;
}
