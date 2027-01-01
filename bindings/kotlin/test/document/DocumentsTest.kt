// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The typed documents of the engines. Run it with -ea and -Xcheck:jni, and give it the path of the
// folder fixtures. The test of Java checks the classes that Kotlin shares with it.

import io.github.bitwisecook.bigip.document.DeviceLink
import io.github.bitwisecook.bigip.document.Finding
import io.github.bitwisecook.bigip.document.as3.Adc
import io.github.bitwisecook.bigip.document.as3.Application
import io.github.bitwisecook.bigip.document.as3.As3Documents
import io.github.bitwisecook.bigip.document.as3.Monitor
import io.github.bitwisecook.bigip.document.as3.MonitorHttp
import io.github.bitwisecook.bigip.document.as3.Pool
import io.github.bitwisecook.bigip.document.as3.ServiceHttps
import io.github.bitwisecook.bigip.document.as3.Tenant
import io.github.bitwisecook.bigip.document.as3.TlsServer
import io.github.bitwisecook.bigip.document.onboarding.OnboardingDocuments
import io.github.bitwisecook.bigip.document.onboarding.SelfIp
import io.github.bitwisecook.bigip.document.onboarding.Vlan
import io.github.bitwisecook.bigip.errors.BigipException
import io.github.bitwisecook.bigip.kotlin.document.*
import io.github.bitwisecook.bigip.kotlin.document.as3.*
import io.github.bitwisecook.bigip.kotlin.document.onboarding.*
import io.github.bitwisecook.bigip.kotlin.errors.code
import io.github.bitwisecook.bigip.kotlin.model.name
import io.github.bitwisecook.bigip.model.ValueOrText
import java.nio.file.Path
import kotlin.io.path.readText
import kotlin.time.Instant

fun same(found: Any?, want: Any?) {
    if (found != want) throw AssertionError("$found is not $want")
}

fun code(call: () -> Any?): String? = (runCatching(call).exceptionOrNull() as? BigipException)?.code

fun main(args: Array<String>) {
    fun fixture(name: String) = Path.of(args[0], "documents", name).readText()

    val as3 = As3Documents.parse(fixture("as3.json"), Adc::class.java)
    same(as3.findings.filter { it.level() == Finding.Level.ERROR }, emptyList<Finding>())
    val service = as3.all<ServiceHttps>().single()
    same(service.virtualPort, 443L)
    same(service.profileHTTP, DeviceLink("/Common/http", "ltm/profile/http"))

    // A service leads to its certificate and key.
    val entry = (service.serverTLS as TlsServer).certificates.single()
    val certificate = entry.certificate.blockOrNull!!
    same(certificate.privateKey, "fixture-hush-key")
    same(certificate.node.usedBy.single().path(), "/shop/web/tls/certificates/0/certificate")

    // A link gives the object that has the name.
    val web = as3.root.objects.ofType<Tenant>().getValue("shop").objects.ofType<Application>().getValue("web")
    val pool = service.pool?.blockOrNull!!
    check(pool === web.objects.ofType<Pool>()["pool"] && pool === as3["/shop/web/pool"])
    same(as3["/shop/web/none"], null)
    same(pool.loadBalancingMode, ValueOrText.of(Pool.LoadBalancingMode.LEAST_CONNECTIONS_MEMBER))
    same(pool.minimumMembersActive to pool.label, 1L to null)
    same(as3.root.controls?.archiveTimestamp, Instant.parse("2026-12-24T18:30:00Z"))

    val monitor = """{"class": "Monitor", "monitorType": "http"}"""
    check(parseAs3<Monitor>(monitor).root is MonitorHttp)

    // A block gives its native object, and a wrong value is an error at its read.
    val own = OnboardingDocuments.parse(fixture("do.json")).all<SelfIp>().first()
    same(own.`object`.name, "/Common/internal-self")
    val faults = OnboardingDocuments.parse(fixture("do-faults.json"))
    same(code { (faults["/Common/wrong-type"] as Vlan).tag }, "bigip.document.type")
    same(code { (faults["/Common/no-vlan"] as SelfIp).vlan }, "bigip.document.missing")
    println("documents: ok")
}
