// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Native NTP readiness from one reviewed appliance and its selected peer.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
    num::NonZeroU32,
    time::Duration,
};

use crate::{
    Call, Class, Error, Problem,
    transport::{ShellCarrier, ShellRequest},
};
use bigip_call::clock::Instant;
use bigip_orchestrator::estate::{
    definitions::Digest,
    inventory::{Time, UtcInterval},
};

const READ_SYSTEM: &str = "export PATH=/usr/bin:/usr/sbin:/bin:/sbin LC_ALL=C; date -u +%s && ntpq -n -c 'rv 0 leap,stratum,peer,offset,rootdelay,rootdisp'";

/// The verified appliance identity, approved upstream IPs and error budget.
#[derive(Clone, Debug)]
pub struct NtpScope {
    pub appliance: Digest,
    pub peers: BTreeSet<IpAddr>,
    pub maximum_error_milliseconds: NonZeroU32,
}

/// The actual selected upstream and conservative UTC interval for one read.
#[derive(Clone, Debug)]
pub struct NtpEvidence {
    pub appliance: Digest,
    pub peer: IpAddr,
    pub stratum: u8,
    pub uncertainty_microseconds: u64,
    pub utc: UtcInterval,
    pub proof: Digest,
}

/// Observe a selected reachable upstream over one host-key-verified shell
/// route. The configured server list is baseline intent and does not qualify
/// clock readiness. The scope must already be bound to this exact carrier.
///
/// # Errors
/// No usable system peer, changed association, excessive uncertainty,
/// unqualified shell, or an unfinished appliance observation.
pub fn read_ntp(
    call: &Call,
    shell: &dyn ShellCarrier,
    scope: &NtpScope,
) -> Result<NtpEvidence, Error> {
    if !shell.protects_shell_replies() || scope.peers.is_empty() {
        return Err(unqualified().into());
    }
    let call = call.capped_within(Duration::from_secs(8));
    let started = Instant::now();
    let first = read_system(shell, &call)?;
    let associate = format!(
        "export PATH=/usr/bin:/usr/sbin:/bin:/sbin LC_ALL=C; ntpq -n -c 'rv {} srcadr,reach'",
        first.association
    );
    let reply = shell_read(shell, &call, &associate)?;
    let selected = parse_vars(&reply)?;
    let peer = value(&selected, "srcadr")?
        .parse::<IpAddr>()
        .map_err(|_| unqualified())?;
    let reach = u8::from_str_radix(value(&selected, "reach")?, 8).map_err(|_| unqualified())?;
    if !scope.peers.contains(&peer)
        || peer.is_loopback()
        || peer.is_unspecified()
        || peer.is_multicast()
        || reach & 1 == 0
    {
        return Err(unqualified().into());
    }
    let last = read_system(shell, &call)?;
    let uncertainty = first.uncertainty.max(last.uncertainty);
    if last.association != first.association
        || last.stratum != first.stratum
        || last.utc < first.utc
        || last.utc.0.saturating_sub(first.utc.0) > started.elapsed().as_secs() + 1
        || uncertainty > u64::from(scope.maximum_error_milliseconds.get()) * 1_000
    {
        return Err(unqualified().into());
    }
    let seconds = uncertainty.div_ceil(1_000_000);
    let utc = UtcInterval::new(
        Time(first.utc.0.saturating_sub(seconds)),
        Time(
            last.utc
                .0
                .checked_add(seconds + 1)
                .ok_or_else(unqualified)?,
        ),
    )
    .ok_or_else(unqualified)?;
    let proof = Digest::of(
        "estate.ntp-readiness",
        &(scope.appliance, peer, first.stratum, uncertainty, utc),
    )
    .map_err(|_| unqualified())?;
    Ok(NtpEvidence {
        appliance: scope.appliance,
        peer,
        stratum: first.stratum,
        uncertainty_microseconds: uncertainty,
        utc,
        proof,
    })
}

struct System {
    association: u16,
    stratum: u8,
    uncertainty: u64,
    utc: Time,
}

fn read_system(shell: &dyn ShellCarrier, call: &Call) -> Result<System, Error> {
    let reply = shell_read(shell, call, READ_SYSTEM)?;
    let (utc, data) = reply.split_once('\n').ok_or_else(unqualified)?;
    let utc = Time(utc.trim().parse().map_err(|_| unqualified())?);
    let data = parse_vars(data)?;
    let stratum = value(&data, "stratum")?
        .parse::<u8>()
        .map_err(|_| unqualified())?;
    let association = value(&data, "peer")?
        .parse::<u16>()
        .map_err(|_| unqualified())?;
    if !matches!(value(&data, "leap")?, "00" | "0")
        || !(1..=15).contains(&stratum)
        || association == 0
    {
        return Err(unqualified().into());
    }
    let offset = microseconds(value(&data, "offset")?)?;
    let delay = microseconds(value(&data, "rootdelay")?)?;
    let dispersion = value(&data, "rootdisp")?;
    if dispersion.starts_with('-') {
        return Err(unqualified().into());
    }
    let dispersion = microseconds(dispersion)?;
    let uncertainty = offset
        .checked_add(delay.div_ceil(2))
        .and_then(|bound| bound.checked_add(dispersion))
        .ok_or_else(unqualified)?;
    Ok(System {
        association,
        stratum,
        uncertainty,
        utc,
    })
}

fn shell_read(shell: &dyn ShellCarrier, call: &Call, command: &str) -> Result<String, Error> {
    call.check()?;
    let reply = shell
        .read(call, &ShellRequest::new(command))
        .map_err(|_| unqualified())?;
    if reply.exit != Some(0) || reply.stdout.len() > 16 * 1024 || !reply.stderr.is_empty() {
        return Err(unqualified().into());
    }
    String::from_utf8(reply.stdout).map_err(|_| unqualified().into())
}

fn parse_vars(data: &str) -> Result<BTreeMap<&str, &str>, Problem> {
    let mut vars = BTreeMap::new();
    for value in data.split([',', '\n']) {
        if let Some((key, value)) = value.trim().split_once('=')
            && vars.insert(key.trim(), value.trim()).is_some()
        {
            return Err(unqualified());
        }
    }
    Ok(vars)
}

fn value<'a>(vars: &BTreeMap<&str, &'a str>, key: &str) -> Result<&'a str, Problem> {
    vars.get(key).copied().ok_or_else(unqualified)
}

fn microseconds(value: &str) -> Result<u64, Problem> {
    let value = value.strip_prefix(['-', '+']).unwrap_or(value);
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if whole.is_empty()
        || fraction.len() > 6
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(unqualified());
    }
    let whole = whole.parse::<u64>().map_err(|_| unqualified())?;
    let mut fraction = fraction.bytes().chain(std::iter::repeat(b'0'));
    let micro = (&mut fraction)
        .take(3)
        .fold(0u64, |sum, digit| sum * 10 + u64::from(digit - b'0'));
    let rounded = u64::from(fraction.take(3).any(|digit| digit != b'0'));
    whole
        .checked_mul(1_000)
        .and_then(|whole| whole.checked_add(micro + rounded))
        .ok_or_else(unqualified)
}

fn unqualified() -> Problem {
    Problem::new(
        Class::Integrity,
        "bigip.preview.incomplete-baseline",
        "the appliance did not establish an approved NTP peer and clock quality",
    )
}

#[cfg(test)]
mod tests {
    use std::{collections::VecDeque, sync::Mutex};

    use super::*;
    use crate::transport::ShellReply;

    struct Appliance(Mutex<VecDeque<(&'static str, &'static str)>>);

    impl ShellCarrier for Appliance {
        fn run(&self, _: &Call, _: &ShellRequest) -> Result<ShellReply, Problem> {
            panic!("NTP readiness uses a read-only shell")
        }

        fn read(&self, _: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
            let (command, output) = self.0.lock().unwrap().pop_front().unwrap();
            assert!(request.command.ends_with(command));
            assert!(request.input.is_none());
            Ok(ShellReply {
                stdout: output.into(),
                stderr: Vec::new(),
                exit: Some(0),
            })
        }

        fn protects_shell_replies(&self) -> bool {
            true
        }
    }

    const FIRST: &str = "1800000001\nassocid=0 status=0615 leap_none, sync_ntp\nleap=00, stratum=4, peer=123, offset=-1.321, rootdelay=2.500, rootdisp=3.111\n";
    const LAST: &str =
        "1800000002\nleap=00, stratum=4, peer=123, offset=0.110, rootdelay=2.400, rootdisp=3.110\n";
    const VARS: &str = "rv 0 leap,stratum,peer,offset,rootdelay,rootdisp'";
    const PEER: &str = "rv 123 srcadr,reach'";

    fn scope() -> NtpScope {
        NtpScope {
            appliance: Digest::of("test-appliance", &"lab").unwrap(),
            peers: ["192.0.2.24".parse().unwrap()].into(),
            maximum_error_milliseconds: NonZeroU32::new(10).unwrap(),
        }
    }

    fn appliance(responses: &[(&'static str, &'static str)]) -> Appliance {
        Appliance(Mutex::new(responses.iter().copied().collect()))
    }

    #[test]
    fn selected_reachable_peer_proves_the_whole_uncertain_utc_interval() {
        let source = appliance(&[
            (VARS, FIRST),
            (
                PEER,
                "associd=123 status=961a\nsrcadr=192.0.2.24, reach=377",
            ),
            (VARS, LAST),
        ]);
        let evidence = read_ntp(&Call::new(), &source, &scope()).unwrap();
        assert_eq!(evidence.uncertainty_microseconds, 5682);
        assert_eq!(
            evidence.utc.bounds(),
            (Time(1_800_000_000), Time(1_800_000_004))
        );
        assert!(
            evidence
                .utc
                .within(Time(1_800_000_000), Time(1_800_000_005))
        );
        assert!(
            !evidence
                .utc
                .within(Time(1_800_000_001), Time(1_800_000_005))
        );
        assert!(
            !evidence
                .utc
                .within(Time(1_800_000_000), Time(1_800_000_004))
        );
        assert!(source.0.lock().unwrap().is_empty());
    }

    #[test]
    fn local_clock_foreign_peer_and_unreachable_association_withhold_readiness() {
        for reply in [
            "srcadr=127.127.1.0, reach=377",
            "srcadr=192.0.2.25, reach=377",
            "srcadr=192.0.2.24, reach=376",
        ] {
            let source = appliance(&[(VARS, FIRST), (PEER, reply)]);
            assert!(read_ntp(&Call::new(), &source, &scope()).is_err());
            assert!(source.0.lock().unwrap().is_empty());
        }
        let source = appliance(&[
            (VARS, FIRST),
            (PEER, "srcadr=192.0.2.24, reach=377"),
            (
                VARS,
                "1800000002\nleap=00, stratum=4, peer=124, offset=0.010, rootdelay=2.400, rootdisp=3.110\n",
            ),
        ]);
        assert!(read_ntp(&Call::new(), &source, &scope()).is_err());
    }

    #[test]
    fn fixed_point_measurements_reject_malformed_values_and_round_conservatively() {
        assert_eq!(microseconds("-2.00001").unwrap(), 2001);
        assert_eq!(microseconds("0.15").unwrap(), 150);
        for bad in [
            "",
            ".1",
            "12.0.1",
            "3.0000001",
            "nan",
            "9000000000000000000000000000",
        ] {
            assert!(microseconds(bad).is_err());
        }
    }
}
