# SPDX-License-Identifier: MIT

"""Inspect management access proposals and compare an independent fixture view."""

from bigip_control import Adaptor, Connection, FieldState, Observation, RestDriver
from bigip_control.document import DeviceLink, Document, onboarding
from bigip_control.errors import UnsupportedError
from bigip_control.model import auth
from bigip_control.transport.fixture import FixtureDevice

# Two ways to log in to the device, a role for a group of users, and a rule for passwords.
LDAP = {
    "enabledSourceType": "ldap",
    "fallback": False,
    "ldap": {
        "servers": ["directory.example.test"],
        "ssl": "start-tls",
        "sslCheckPeer": True,
        "bindTimeout": 8,
        "sslCaCert": {"certificate": {"url": "https://ca.example.invalid/directory.pem"}},
    },
    "remoteUsersDefaults": {"role": "auditor", "partitionAccess": "Common"},
}
RADIUS = {
    "enabledSourceType": "radius",
    "radius": {
        "serviceType": "authenticate-only",
        "servers": {"primary": {"server": "192.0.2.60", "port": 18120, "secret": "fixture-only"}},
    },
}
READERS = {"class": "RemoteAuthRole", "attribute": "memberOf=cn=readers", "lineOrder": 1100, "role": "auditor", "userPartition": "Common"}
PASSWORD = {"class": "PasswordPolicy", "lockoutDurationSeconds": 600, "maxLoginFailures": 4, "minLength": 14}


def proposal(access: dict) -> Document:
    # Put one part in a declaration, and check it against the schema.
    declaration = onboarding.parse({
        "class": "Device",
        "schemaVersion": "1.47.0",
        "Common": {
            "class": "Tenant",
            "access": {"class": "Authentication", **access},
            "readers": READERS,
            "password": PASSWORD,
        },
    })
    assert not declaration.findings
    return declaration


def read_authentication(declaration: Document) -> onboarding.Authentication:
    access = declaration.at("/Common/access")
    assert isinstance(access, onboarding.Authentication)
    assert access.enabled_source_type == onboarding.AuthenticationEnabledSourceType.LDAP
    assert access.node.has("fallback") and access.fallback is False
    # `object` shows the native object that this part makes on the device.
    source = access.object
    assert isinstance(source, auth.Source) and source.type == auth.SourceType.LDAP
    assert source.fallback is False
    print(f"LDAP proposal: source {source.type}; explicit fallback {source.fallback}")
    return access


def read_local(declaration: Document) -> None:
    # The declaration does not name a source. The library gives the default of the schema, and the
    # native object tells that the field was not provided.
    local = declaration.at("/Common/access")
    assert isinstance(local, onboarding.AuthenticationLocal)
    assert not local.node.has("enabledSourceType")
    assert local.enabled_source_type == onboarding.AuthenticationEnabledSourceType.LOCAL
    try:
        _ = local.object.type
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-provided"
        print(f"Omitted source: parser {local.enabled_source_type}; projected type {error.code}")
    else:
        raise AssertionError("The projection must not supply the omitted type in this fixture")


def read_ldap_selection(access: onboarding.Authentication) -> tuple[onboarding.AuthenticationLdap, auth.Ldap]:
    assert isinstance(access, onboarding.AuthenticationWithLdap)
    settings = access.ldap
    assert isinstance(settings, onboarding.AuthenticationLdap)
    # One LDAP part makes four native objects.
    source, remote_user, directory, certificate = access.native_objects
    assert isinstance(source, auth.Source) and isinstance(remote_user, auth.RemoteUser)
    assert isinstance(directory, auth.Ldap) and certificate.KIND == "sys/file/ssl-cert"
    print(f"LDAP projections: {source.KIND}, {remote_user.KIND}, {directory.KIND}, {certificate.KIND}")
    return settings, directory


def read_ldap_settings(settings: onboarding.AuthenticationLdap, directory: auth.Ldap) -> onboarding.AuthenticationLdapSslCaCert:
    assert settings.servers == ("directory.example.test",) and settings.ssl_check_peer
    assert settings.ssl == onboarding.AuthenticationLdapSsl.START_TLS
    assert settings.bind_timeout == directory.bind_timeout == 8
    # The schema has a default for this time, but the declaration does not set it.
    assert not settings.node.has("searchTimeout") and settings.search_timeout == 30
    try:
        _ = directory.search_timeout
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-provided"
        print(f"LDAP: bind {settings.bind_timeout} s; default search {settings.search_timeout} s; projection {error.code}")
    else:
        raise AssertionError("The projection must not supply the omitted search timeout")
    trust = settings.ssl_ca_cert
    assert isinstance(trust, onboarding.AuthenticationLdapSslCaCert)
    return trust


def read_ldap_trust(trust: onboarding.AuthenticationLdapSslCaCert) -> onboarding.CertificateSource:
    # The device needs only the CA certificate to verify the LDAP server.
    certificate = trust.certificate
    assert isinstance(certificate, onboarding.CertificateSource) and trust.private_key is None
    print("LDAP trust: CA certificate source; private key unspecified")
    return certificate


def read_certificate_source(certificate: onboarding.CertificateSource) -> None:
    # The certificate comes from a URL. The library does not read it here.
    assert certificate.url == "https://ca.example.invalid/directory.pem" and certificate.base64 is None
    print(f"CA source URL: {certificate.url}; inline data unspecified")


def read_remote_defaults(access: onboarding.Authentication) -> None:
    defaults = access.remote_users_defaults
    assert isinstance(defaults, onboarding.AuthenticationRemoteUsersDefaults)
    assert defaults.role == onboarding.AuthenticationRemoteUsersDefaultsRole.AUDITOR
    assert defaults.partition_access == onboarding.AuthenticationRemoteUsersDefaultsPartitionAccess.COMMON
    # A remote user without a role gets these rights.
    assert defaults.terminal_access == onboarding.AuthenticationRemoteUsersDefaultsTerminalAccess.DISABLED
    assert not defaults.node.has("terminalAccess")
    print(f"Remote defaults: {defaults.role}, partition {defaults.partition_access}; default terminal {defaults.terminal_access}")


def read_radius_selection(declaration: Document) -> onboarding.AuthenticationRadius:
    radius_access = declaration.at("/Common/access")
    assert isinstance(radius_access, onboarding.AuthenticationWithRadius)
    assert radius_access.object.type == auth.SourceType.RADIUS and not radius_access.node.has("fallback")
    assert radius_access.fallback is False
    try:
        _ = radius_access.object.fallback
    except UnsupportedError as error:
        assert error.code == "bigip.view.not-provided"
        print(f"RADIUS proposal: parser fallback {radius_access.fallback}; projected fallback {error.code}")
    else:
        raise AssertionError("The projection must not supply the omitted fallback")
    # RADIUS has its own settings, with one or two servers.
    radius = radius_access.radius
    assert isinstance(radius, onboarding.AuthenticationRadius)
    return radius


def read_radius_settings(radius: onboarding.AuthenticationRadius) -> onboarding.AuthenticationRadiusServers:
    assert radius.service_type == onboarding.AuthenticationRadiusServiceType.AUTHENTICATE_ONLY
    assert isinstance(radius.servers, onboarding.AuthenticationRadiusServers)
    print(f"RADIUS service type: {radius.service_type}")
    return radius.servers


def read_radius_servers(servers: onboarding.AuthenticationRadiusServers) -> onboarding.RadiusServer:
    primary = servers.primary
    assert isinstance(primary, onboarding.RadiusServer) and servers.secondary is None
    print("RADIUS servers: primary present; secondary unspecified")
    return primary


def read_radius_endpoint(primary: onboarding.RadiusServer) -> None:
    assert primary.server == "192.0.2.60" and primary.port == 18120
    print(f"RADIUS endpoint: {primary.server}:{primary.port}")


def read_role(declaration: Document) -> onboarding.RemoteAuthRole:
    role = declaration.at("/Common/readers")
    assert isinstance(role, onboarding.RemoteAuthRole)
    assert role.line_order == 1100 and role.role == onboarding.RemoteAuthRoleRole.AUDITOR
    # The role gives its users the rights in one partition. The view does not have that partition.
    link = role.user_partition
    assert isinstance(link, DeviceLink) and link.path == "Common" and link.kinds == ("auth/partition",)
    projected = role.object
    assert isinstance(projected, auth.RemoteRoleRoleInfo) and projected.line_order == role.line_order
    assert projected.links.user_partition.reason == "not-loaded"
    print(f"Role proposal: order {role.line_order}; partition link {link.path} is not loaded")
    return role


def read_password_policy(declaration: Document) -> None:
    policy = declaration.at("/Common/password")
    assert isinstance(policy, onboarding.PasswordPolicy)
    # The declaration and the native object use different names for the same value.
    assert policy.lockout_duration_seconds == policy.object.lockout_duration == 600
    assert policy.max_login_failures == policy.object.max_login_failures == 4
    print(f"Password proposal: {policy.max_login_failures} failures; lockout {policy.lockout_duration_seconds} s")


# This source gives the saved state of a device, which is different from the declaration.
class SavedAccess:
    """Supply separate synthetic observations instead of using the proposal as readback."""

    name = "fixture"

    def observe(self, keys):
        for key in keys:
            record = Observation(key, source=self.name, complete=True)
            if key.kind == auth.Source.KIND:
                record.set("type", FieldState.explicit("ldap"))
            elif key.kind == auth.RemoteRole.KIND:
                name = "readers"
                entry = Observation(key.part(auth.RemoteRoleRoleInfo.KIND, name), source=self.name, complete=False)
                entry.set("line-order", FieldState.explicit(900))
                record.set("role-info", FieldState.explicit([name]))
                record.add_part(entry)
            else:
                assert key.kind == auth.Partition.KIND
            yield record


def compare_fixture_observations(role: onboarding.RemoteAuthRole) -> None:
    link = role.user_partition
    assert isinstance(link, DeviceLink)
    wire = FixtureDevice.with_pool("/P/unused", [("/P/test:80", 1)])
    with Adaptor.open({"staging": RestDriver(Connection.exchange(wire))}) as api:
        api.add_source("staging", SavedAccess())
        device = api.device("staging")
        source = device.key(auth.Source, "")
        roles = device.key(auth.RemoteRole, "")
        partition_key = device.key(auth.Partition, "Common")
        view = device.load(keys=[source, roles, partition_key])
        partition = link.find(view)
        observed = view.get(roles).role_info["readers"]
        assert isinstance(partition, auth.Partition) and partition.ref == partition_key
        assert view.get(source).type == auth.SourceType.LDAP
        assert observed.line_order == 900 and observed.line_order != role.line_order
        assert not wire.log
        print(f"Independent fixture: partition {partition.name} resolved; role order {observed.line_order} differs from proposal")


if __name__ == "__main__":
    ldap = proposal(LDAP)
    planned = read_authentication(ldap)
    read_local(proposal({}))
    settings, directory = read_ldap_selection(planned)
    trust = read_ldap_settings(settings, directory)
    certificate = read_ldap_trust(trust)
    read_certificate_source(certificate)
    read_remote_defaults(planned)
    radius = read_radius_selection(proposal(RADIUS))
    servers = read_radius_settings(radius)
    read_radius_endpoint(read_radius_servers(servers))
    role = read_role(ldap)
    read_password_policy(ldap)
    compare_fixture_observations(role)
