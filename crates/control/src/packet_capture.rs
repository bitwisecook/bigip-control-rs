// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Capture packets on one named member with a qualified synchronous carrier.
//!
//! The supplied carrier must enforce the device-side time and output limits,
//! reserve the output exclusively and wait for the capture to exit. The stock
//! artefact route has no qualified watchdog or output ownership receipt. File
//! rotation can wait for a matching packet, including on an idle interface.
//! This API does not expose a running session or an interactive stop. A
//! cancelled call or a lost reply does not prove that the process exited.
//! Protect capture bytes and retain them only as long as needed.

use std::{fmt, net::IpAddr, num::NonZeroU16, path::Path};

use crate::{
    Call, Class, Delivery, Problem,
    files::{Area, Digest, Fetched, FileName, artefact::ArtefactRef},
};

const F5_FILE_INFO_OFFSET: usize = 12;
const F5_FILE_INFO_MARKER: &[u8] = b"\x05\xffF5-Pseudo-pkt\0";
const F5_MIN_SNAPSHOT: u32 = 28;

/// The member and boot selected by the caller.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CaptureMember {
    /// The registered authority.
    pub authority: Box<str>,
    /// The physical member identity.
    pub member: Box<str>,
    /// The current boot or incarnation identifier.
    pub incarnation: Box<str>,
}

/// The protocol of a port filter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PortProtocol {
    /// TCP.
    Tcp,
    /// UDP.
    Udp,
}

/// A filter for one address, with or without a transport port.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureFilter {
    /// Packets with this source or destination address.
    Host(IpAddr),
    /// Packets with this address and protocol port.
    HostPort {
        /// The source or destination address.
        host: IpAddr,
        /// The transport protocol.
        protocol: PortProtocol,
        /// The source or destination port.
        port: NonZeroU16,
    },
}

/// The expected structure of the closed PCAP file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum CaptureFormat {
    /// Classic PCAP 2.4. Every record counts as a packet.
    Classic,
    /// Ethernet PCAP 2.4 with up to one complete F5 file-information record
    /// at the start. That record takes space in the file but does not count
    /// as captured traffic.
    F5FileInfo,
}

/// Per-request limits for one classic PCAP 2.4 file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CaptureLimits {
    /// Maximum device capture time, from 1 to 60 seconds.
    pub seconds: u32,
    /// Maximum packet count, from 1 to 4096.
    pub packets: u32,
    /// Maximum captured bytes per packet, from 1 to 2048.
    pub snapshot: u32,
}

/// A checked output name, interface, filter and limit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CaptureRequest {
    name: FileName,
    interface: Box<str>,
    filter: CaptureFilter,
    limits: CaptureLimits,
    format: CaptureFormat,
}

impl CaptureRequest {
    /// Checks the request before a carrier can send it. Use a fresh output name
    /// ending in .pcap and one interface name. The name alone gives no ownership.
    ///
    /// # Errors
    ///
    /// Returns an invalid request problem for an invalid name, interface,
    /// filter or limit.
    pub fn new(
        name: FileName,
        interface: &str,
        filter: CaptureFilter,
        limits: CaptureLimits,
    ) -> Result<Self, Problem> {
        let host = match filter {
            CaptureFilter::Host(host) | CaptureFilter::HostPort { host, .. } => host,
        };
        let segments = interface.strip_prefix('/').unwrap_or(interface);
        let interface_is_named = interface.len() <= 128
            && segments != "any"
            && segments.split('/').all(|segment| {
                segment.starts_with(|c: char| c.is_ascii_alphanumeric())
                    && segment
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
            });
        let pcap_name = Path::new(name.as_str())
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pcap"));
        if !pcap_name
            || !interface_is_named
            || host.is_unspecified()
            || !(1..=60).contains(&limits.seconds)
            || !(1..=4096).contains(&limits.packets)
            || !(1..=2048).contains(&limits.snapshot)
        {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.capture.request",
                "the capture requires a valid .pcap name, interface, host filter and limits",
            ));
        }
        Ok(Self {
            name,
            interface: interface.into(),
            filter,
            limits,
            format: CaptureFormat::Classic,
        })
    }

    /// The requested output file name.
    #[must_use]
    pub const fn name(&self) -> &FileName {
        &self.name
    }

    /// The interface to qualify on the member.
    #[must_use]
    pub fn interface(&self) -> &str {
        &self.interface
    }

    /// The exact selective filter.
    #[must_use]
    pub const fn filter(&self) -> CaptureFilter {
        self.filter
    }

    /// The device-side time, packet and snapshot limits.
    #[must_use]
    pub const fn limits(&self) -> CaptureLimits {
        self.limits
    }

    /// Selects the format that the carrier must produce. Classic is the default.
    ///
    /// # Errors
    /// F5 file information needs at least 28 captured bytes for its frame marker.
    pub fn with_format(mut self, format: CaptureFormat) -> Result<Self, Problem> {
        if format == CaptureFormat::F5FileInfo && self.limits.snapshot < F5_MIN_SNAPSHOT {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.capture.request",
                "F5 file information requires a snapshot of at least 28 bytes",
            ));
        }
        self.format = format;
        Ok(self)
    }

    /// The expected format for the carrier and fetched files.
    #[must_use]
    pub const fn format(&self) -> CaptureFormat {
        self.format
    }

    /// The largest valid file for the selected format and limits. F5 file
    /// information reserves one additional record within the snapshot limit.
    #[must_use]
    pub fn file_bytes(&self) -> u64 {
        let records =
            u64::from(self.limits.packets) + u64::from(self.format == CaptureFormat::F5FileInfo);
        24 + records * (16 + u64::from(self.limits.snapshot))
    }
}

/// Why the supervised capture process exited.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureEnd {
    /// The device reached the requested packet count.
    PacketLimit,
    /// The watchdog stopped the capture at the device time limit.
    TimeLimit,
}

/// The carrier's evidence of an exited capture and a closed file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClosedCapture {
    /// Member and incarnation witnessed by the capture carrier.
    pub member: CaptureMember,
    /// Path, size and digest of the closed output.
    pub artefact: ArtefactRef,
    /// The carrier's non-secret identity of this exclusive file generation.
    /// A path or content digest alone cannot identify the generation.
    pub file_generation: Box<str>,
    /// Why the process exited.
    pub ended: CaptureEnd,
}

/// The result of conditional removal on the original member.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureRemoval {
    /// The carrier removed the exact generation and verified its removal.
    Removed,
    /// The carrier verified that the expected path is already absent.
    AlreadyAbsent,
}

/// A caller-supplied carrier for one member. All three methods must use the
/// same pinned member and incarnation. This port cannot be fulfilled with
/// pathname checks and an ordinary unlink.
pub trait CaptureCarrier {
    /// Starts once after exclusive output reservation. Enforces all device
    /// limits, including the time limit on an idle interface, and uses the
    /// requested format. Returns only
    /// after the owned process has exited and closed the output.
    ///
    /// # Errors
    ///
    /// Refuses unqualified routes before dispatch. A lost reply can leave
    /// persistent output. Preserve delivery and reconciliation evidence.
    fn capture(
        &self,
        call: &Call,
        member: &CaptureMember,
        request: &CaptureRequest,
    ) -> Result<ClosedCapture, Problem>;

    /// Opens the exact file generation in the receipt, on the same member
    /// and incarnation. Applies the byte limit before allocating or streaming
    /// more data.
    ///
    /// # Errors
    ///
    /// Refuses an identity change or a file outside the limit. Leaves the
    /// output intact on failure.
    fn fetch(&self, call: &Call, file: &ClosedCapture, limit: u64) -> Result<Vec<u8>, Problem>;

    /// Conditionally removes only the owned generation and verifies the
    /// result. A replacement must remain untouched, even with the same digest.
    ///
    /// # Errors
    ///
    /// Refuses an identity change. On an uncertain removal, returns the
    /// last delivery evidence. Does not select another route.
    fn discard(&self, call: &Call, file: &ClosedCapture) -> Result<CaptureRemoval, Problem>;
}

/// A completed capture bound to the port that made it. Dropping this handle
/// leaves the output on the member.
pub struct CompletedCapture<'a> {
    carrier: &'a dyn CaptureCarrier,
    receipt: ClosedCapture,
    request: CaptureRequest,
}

impl fmt::Debug for CompletedCapture<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompletedCapture")
            .field("receipt", &self.receipt)
            .field("request", &self.request)
            .finish_non_exhaustive()
    }
}

impl CompletedCapture<'_> {
    /// The verified scope and the carrier's closed-file evidence.
    #[must_use]
    pub const fn receipt(&self) -> &ClosedCapture {
        &self.receipt
    }

    /// The exact request used to make this capture.
    #[must_use]
    pub const fn request(&self) -> &CaptureRequest {
        &self.request
    }

    /// Gets the closed PCAP from the same route. Checks the file size, digest,
    /// PCAP structure, packet count and snapshot limits before returning bytes.
    ///
    /// # Errors
    ///
    /// Refuses a small byte limit, a changed or invalid file, or a failed read.
    /// A refusal leaves the handle and the remote output available.
    pub fn fetch(&self, call: &Call, limit: u64) -> Result<Fetched, Problem> {
        let artefact = &self.receipt.artefact;
        if artefact.size > limit {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.capture.limit",
                "the capture exceeds the caller byte limit",
            ));
        }
        call.check()?;
        let bytes = self.carrier.fetch(call, &self.receipt, artefact.size)?;
        if u64::try_from(bytes.len()) != Ok(artefact.size)
            || !valid_pcap(
                &bytes,
                self.request.limits,
                self.request.format,
                self.receipt.ended,
            )
            || Digest::of(&bytes) != artefact.digest
        {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.capture.content",
                "the fetched PCAP does not match the capture receipt or limits",
            )
            .delivered(Delivery::Answered));
        }
        Ok(Fetched {
            bytes,
            digest: artefact.digest.clone(),
            unencrypted_export: false,
        })
    }

    /// Removes only the original output after a fresh same-member check by
    /// the port. A rejected fetch never removes the file automatically.
    ///
    /// # Errors
    ///
    /// Refuses a replacement, a member or incarnation change, or a failure
    /// of the carrier. Inspect delivery before deciding what to do next.
    pub fn discard(&self, call: &Call) -> Result<CaptureRemoval, Problem> {
        call.check()?;
        self.carrier.discard(call, &self.receipt)
    }
}

pub(crate) fn capture<'a>(
    authority: &str,
    call: &Call,
    member: &CaptureMember,
    request: CaptureRequest,
    runner: Option<&'a dyn CaptureCarrier>,
) -> Result<CompletedCapture<'a>, Problem> {
    if member.authority.as_ref() != authority
        || member.member.is_empty()
        || member.incarnation.is_empty()
    {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.capture.member",
            "the capture needs this authority and an explicit member and incarnation",
        ));
    }
    let carrier = runner.ok_or_else(|| {
        Problem::new(
            Class::Unsupported,
            "bigip.capture.carrier",
            "no qualified carrier can enforce an idle capture deadline and exclusive file ownership",
        )
    })?;
    call.check()?;
    let receipt = carrier.capture(call, member, &request)?;
    let artefact = &receipt.artefact;
    let path = format!("/shared/tmp/{}", request.name.as_str());
    if receipt.member != *member
        || artefact.file.name != request.name
        || artefact.file.area != Area::new("shared-tmp")
        || artefact.file.path.as_ref() != path
        || !(24..=request.file_bytes()).contains(&artefact.size)
        || artefact.unencrypted_export
        || receipt.file_generation.is_empty()
    {
        return Err(Problem::new(
            Class::Integrity,
            "bigip.capture.receipt",
            "the carrier did not prove the member and closed capture output",
        )
        .target(path.as_str())
        .delivered(Delivery::MaybeDelivered));
    }
    Ok(CompletedCapture {
        carrier,
        receipt,
        request,
    })
}

fn valid_pcap(
    bytes: &[u8],
    limits: CaptureLimits,
    format: CaptureFormat,
    ended: CaptureEnd,
) -> bool {
    let Some((header, mut packets)) = bytes.split_first_chunk::<24>() else {
        return false;
    };
    let little_endian = match header[..4] {
        [0xd4, 0xc3, 0xb2, 0xa1] | [0x4d, 0x3c, 0xb2, 0xa1] => true,
        [0xa1, 0xb2, 0xc3, 0xd4] | [0xa1, 0xb2, 0x3c, 0x4d] => false,
        _ => return false,
    };
    let number: fn([u8; 4]) -> u32 = if little_endian {
        u32::from_le_bytes
    } else {
        u32::from_be_bytes
    };
    let version = if little_endian {
        [2, 0, 4, 0]
    } else {
        [0, 2, 0, 4]
    };
    let wire_snapshot = number(header[16..20].try_into().expect("fixed PCAP header"));
    if header[4..8] != version || !(1..=limits.snapshot).contains(&wire_snapshot) {
        return false;
    }
    let f5 = format == CaptureFormat::F5FileInfo;
    // LINKTYPE_ETHERNET is required for the native file-information frame.
    if f5
        && (wire_snapshot < F5_MIN_SNAPSHOT
            || number(header[20..24].try_into().expect("fixed PCAP header")) != 1)
    {
        return false;
    }
    let mut count = 0;
    let mut first = true;
    while !packets.is_empty() {
        let Some((header, data)) = packets.split_first_chunk::<16>() else {
            return false;
        };
        let captured = number(header[8..12].try_into().expect("fixed packet header"));
        let original = number(header[12..16].try_into().expect("fixed packet header"));
        if captured > wire_snapshot || captured > original {
            return false;
        }
        let Some((frame, next)) = data.split_at_checked(captured as usize) else {
            return false;
        };
        let type_and_payload = frame.get(F5_FILE_INFO_OFFSET..).unwrap_or_default();
        if f5 && type_and_payload.starts_with(b"\x05\xff") {
            if !first || captured != original || !type_and_payload.starts_with(F5_FILE_INFO_MARKER)
            {
                return false;
            }
        } else {
            count += 1;
            if count > limits.packets {
                return false;
            }
        }
        first = false;
        packets = next;
    }
    ended == CaptureEnd::TimeLimit || count == limits.packets
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, net::Ipv4Addr};

    use crate::files::DeviceFile;

    use super::*;

    const LIMITS: CaptureLimits = CaptureLimits {
        seconds: 2,
        packets: 1,
        snapshot: 64,
    };
    const HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    const NAME: &str = "checkout-1.pcap";

    fn member() -> CaptureMember {
        CaptureMember {
            authority: "east".into(),
            member: "ltm-a".into(),
            incarnation: "boot-1".into(),
        }
    }

    fn request() -> CaptureRequest {
        let filter = CaptureFilter::HostPort {
            host: HOST,
            protocol: PortProtocol::Tcp,
            port: NonZeroU16::new(443).unwrap(),
        };
        CaptureRequest::new(FileName::new(NAME).unwrap(), "/Common/vlan", filter, LIMITS).unwrap()
    }

    fn pcap() -> Vec<u8> {
        let mut bytes = vec![0; 24 + 16 + 4];
        bytes[..8].copy_from_slice(&[0xd4, 0xc3, 0xb2, 0xa1, 2, 0, 4, 0]);
        bytes[16] = 64;
        bytes[20] = 1;
        bytes[32] = 4;
        bytes[36] = 4;
        bytes[40..].copy_from_slice(b"test");
        bytes
    }

    fn ethernet_capture() -> Vec<u8> {
        let mut bytes = pcap();
        bytes.resize(24 + 16 + 64, 0);
        bytes[32] = 64;
        bytes[36] = 64;
        bytes[40..54].copy_from_slice(b"\x02\0\0\0\0\x01\x02\0\0\0\0\x02\x08\0");
        bytes
    }

    fn file_info_record() -> Vec<u8> {
        let mut bytes = vec![0; 16 + 64];
        bytes[8..12].copy_from_slice(&64_u32.to_le_bytes());
        bytes[12..16].copy_from_slice(&64_u32.to_le_bytes());
        bytes[28..44].copy_from_slice(b"\x05\xffF5-Pseudo-pkt\0");
        bytes
    }

    fn f5_capture(records: &[&[u8]], ended: CaptureEnd) -> bool {
        let mut bytes = pcap()[..24].to_vec();
        for record in records {
            bytes.extend_from_slice(record);
        }
        valid_pcap(&bytes, LIMITS, CaptureFormat::F5FileInfo, ended)
    }

    struct Fixture {
        file: RefCell<Option<ClosedCapture>>,
        alternate_boot: bool,
        bytes: RefCell<Vec<u8>>,
        calls: RefCell<Vec<&'static str>>,
    }

    impl Fixture {
        fn new() -> Self {
            Self {
                file: RefCell::new(None),
                alternate_boot: false,
                bytes: RefCell::new(pcap()),
                calls: RefCell::new(vec![]),
            }
        }
    }

    impl CaptureCarrier for Fixture {
        fn capture(
            &self,
            _: &Call,
            member: &CaptureMember,
            request: &CaptureRequest,
        ) -> Result<ClosedCapture, Problem> {
            self.calls.borrow_mut().push("capture");
            if self.file.borrow().is_some() {
                return Err(Problem::new(
                    Class::Conflict,
                    "fixture.exists",
                    "output exists",
                ));
            }
            assert_eq!(request.interface(), "/Common/vlan");
            assert_eq!(request.limits(), LIMITS);
            let bytes = self.bytes.borrow();
            let receipt = ClosedCapture {
                member: member.clone(),
                artefact: ArtefactRef {
                    file: DeviceFile {
                        area: Area::new("shared-tmp"),
                        name: request.name().clone(),
                        path: format!("/shared/tmp/{}", request.name().as_str()).into(),
                    },
                    size: bytes.len() as u64,
                    digest: Digest::of(&bytes),
                    warnings: vec![],
                    unencrypted_export: false,
                },
                file_generation: "exclusive-generation-1".into(),
                ended: CaptureEnd::PacketLimit,
            };
            self.file.replace(Some(receipt.clone()));
            if self.alternate_boot {
                let mut receipt = receipt;
                receipt.member.incarnation = "boot-2".into();
                return Ok(receipt);
            }
            Ok(receipt)
        }

        fn fetch(&self, _: &Call, file: &ClosedCapture, limit: u64) -> Result<Vec<u8>, Problem> {
            self.calls.borrow_mut().push("fetch");
            if self.file.borrow().as_ref() != Some(file) {
                return Err(Problem::new(
                    Class::Stale,
                    "fixture.changed",
                    "capture changed",
                ));
            }
            assert_eq!(limit, file.artefact.size);
            Ok(self.bytes.borrow().clone())
        }

        fn discard(&self, _: &Call, file: &ClosedCapture) -> Result<CaptureRemoval, Problem> {
            self.calls.borrow_mut().push("discard");
            let mut slot = self.file.borrow_mut();
            if slot.is_none() {
                return Ok(CaptureRemoval::AlreadyAbsent);
            }
            if slot.as_ref() != Some(file) {
                return Err(Problem::new(
                    Class::Stale,
                    "fixture.changed",
                    "capture changed",
                ));
            }
            *slot = None;
            Ok(CaptureRemoval::Removed)
        }
    }

    #[test]
    fn native_and_wrong_member_refuse_without_dispatch() {
        let call = Call::new();
        let runner = Fixture::new();
        let native = capture("east", &call, &member(), request(), None).unwrap_err();
        assert_eq!(native.code, "bigip.capture.carrier");
        assert_eq!(native.delivery, Delivery::NotSent);
        let wrong = capture("west", &call, &member(), request(), Some(&runner)).unwrap_err();
        assert_eq!(wrong.code, "bigip.capture.member");
        call.cancel();
        let cancelled = capture("east", &call, &member(), request(), Some(&runner)).unwrap_err();
        assert_eq!(cancelled.class, Class::Cancelled);
        assert!(runner.calls.borrow().is_empty());
    }

    #[test]
    fn request_has_one_typed_filter_bounded_classic_output() {
        let name = FileName::new(NAME).unwrap();
        let filter = CaptureFilter::Host(HOST);
        for interface in ["any", "", "-w", "/Common/../wrong", "//x", "0.0 -w"] {
            assert!(CaptureRequest::new(name.clone(), interface, filter, LIMITS).is_err());
        }
        let longer = CaptureLimits {
            seconds: 61,
            ..LIMITS
        };
        assert!(CaptureRequest::new(name.clone(), "0.0", filter, longer).is_err());
        let bad_name = FileName::new("not-a-capture").unwrap();
        assert!(CaptureRequest::new(bad_name, "0.0", filter, LIMITS).is_err());
        let request = CaptureRequest::new(name, "0.0", filter, LIMITS).unwrap();
        assert_eq!(request.file_bytes(), 104);
        assert_eq!(request.filter(), filter);
    }

    #[test]
    fn completion_fetch_and_idempotent_discard_use_the_same_owned_output() {
        let call = Call::new();
        let runner = Fixture::new();
        let run = capture("east", &call, &member(), request(), Some(&runner)).unwrap();
        assert_eq!(run.receipt().member, member());
        assert_eq!(run.request(), &request());
        let limit = run.receipt().artefact.size;
        let problem = run.fetch(&call, limit - 1).unwrap_err();
        assert_eq!(problem.delivery, Delivery::NotSent);
        assert_eq!(&*runner.calls.borrow(), &["capture"]);

        let fetched = run.fetch(&call, limit).unwrap();
        assert_eq!(fetched.bytes, pcap());
        assert_eq!(fetched.digest, Digest::of(&pcap()));
        assert_eq!(run.discard(&call).unwrap(), CaptureRemoval::Removed);
        assert_eq!(run.discard(&call).unwrap(), CaptureRemoval::AlreadyAbsent);
        assert_eq!(
            &*runner.calls.borrow(),
            &["capture", "fetch", "discard", "discard"]
        );
    }

    #[test]
    fn replacement_and_corrupt_download_are_never_removed() {
        let call = Call::new();
        let runner = Fixture::new();
        let run = capture("east", &call, &member(), request(), Some(&runner)).unwrap();
        runner.bytes.borrow_mut()[42] ^= 1;
        assert_eq!(
            run.fetch(&call, 512).unwrap_err().code,
            "bigip.capture.content"
        );
        assert_eq!(&*runner.calls.borrow(), &["capture", "fetch"]);
        assert!(runner.file.borrow().is_some());

        // The replacement has the original size, path and digest.
        runner.bytes.replace(pcap());
        runner.file.borrow_mut().as_mut().unwrap().file_generation = "replacement".into();
        assert_eq!(run.fetch(&call, 512).unwrap_err().class, Class::Stale);
        assert_eq!(run.discard(&call).unwrap_err().class, Class::Stale);
        assert!(runner.file.borrow().is_some());
    }

    #[test]
    fn pcap_checks_packet_boundaries_even_if_the_digest_agrees() {
        let bytes = pcap();
        assert!(valid_pcap(
            &bytes,
            LIMITS,
            CaptureFormat::Classic,
            CaptureEnd::PacketLimit
        ));
        assert!(valid_pcap(
            &bytes[..24],
            LIMITS,
            CaptureFormat::Classic,
            CaptureEnd::TimeLimit
        ));
        assert!(!valid_pcap(
            &bytes[..24],
            LIMITS,
            CaptureFormat::Classic,
            CaptureEnd::PacketLimit
        ));
        assert!(!valid_pcap(
            &bytes[..43],
            LIMITS,
            CaptureFormat::Classic,
            CaptureEnd::TimeLimit
        ));
        let mut too_many = bytes.clone();
        too_many.extend_from_slice(&bytes[24..]);
        assert!(!valid_pcap(
            &too_many,
            LIMITS,
            CaptureFormat::Classic,
            CaptureEnd::TimeLimit
        ));
    }

    #[test]
    fn f5_file_info_does_not_count_as_captured_traffic() {
        let info = file_info_record();
        let ordinary = ethernet_capture();
        let packet = &ordinary[24..];
        assert!(f5_capture(&[&info, packet], CaptureEnd::PacketLimit));
        assert!(f5_capture(&[&info], CaptureEnd::TimeLimit));
        assert!(f5_capture(&[packet], CaptureEnd::PacketLimit));
        assert!(!f5_capture(&[&info], CaptureEnd::PacketLimit));
        assert!(!f5_capture(&[&info, packet, packet], CaptureEnd::TimeLimit));

        let mut bytes = ordinary[..24].to_vec();
        bytes.extend_from_slice(&info);
        bytes.extend_from_slice(packet);
        assert!(!valid_pcap(
            &bytes,
            LIMITS,
            CaptureFormat::Classic,
            CaptureEnd::PacketLimit
        ));
        bytes[20] = 113; // LINKTYPE_LINUX_SLL, where an Ethernet offset is meaningless.
        assert!(!valid_pcap(
            &bytes,
            LIMITS,
            CaptureFormat::F5FileInfo,
            CaptureEnd::PacketLimit
        ));
    }

    #[test]
    fn f5_file_info_must_be_first_complete_and_exact() {
        let info = file_info_record();
        let ordinary = ethernet_capture();
        let packet = &ordinary[24..];
        assert!(!f5_capture(&[packet, &info], CaptureEnd::TimeLimit));
        assert!(!f5_capture(&[&info, &info], CaptureEnd::TimeLimit));
        assert!(!f5_capture(&[&info[..79]], CaptureEnd::TimeLimit));
        let mut truncated = info.clone();
        truncated[12] = 65;
        assert!(!f5_capture(&[&truncated], CaptureEnd::TimeLimit));
        let mut lookalike = info.clone();
        lookalike[43] = b'!';
        assert!(!f5_capture(&[&lookalike], CaptureEnd::TimeLimit));
        let mut over_snapshot = info;
        over_snapshot[8] = 65;
        over_snapshot[12] = 65;
        over_snapshot.push(0);
        assert!(!f5_capture(&[&over_snapshot], CaptureEnd::TimeLimit));
    }

    #[test]
    fn f5_quiet_capture_shape_and_minimum_snapshot() {
        let limits = CaptureLimits {
            snapshot: 96,
            ..LIMITS
        };
        let mut bytes = pcap()[..24].to_vec();
        bytes[16] = 96;
        let mut info = file_info_record();
        info[8] = 96;
        info[12] = 96;
        info.resize(16 + 96, 0);
        bytes.extend_from_slice(&info);
        assert_eq!(bytes.len(), 136);
        assert!(valid_pcap(
            &bytes,
            limits,
            CaptureFormat::F5FileInfo,
            CaptureEnd::TimeLimit
        ));
        assert!(!valid_pcap(
            &bytes,
            limits,
            CaptureFormat::F5FileInfo,
            CaptureEnd::PacketLimit
        ));

        let request = CaptureRequest::new(
            FileName::new(NAME).unwrap(),
            "lo",
            CaptureFilter::Host(HOST),
            CaptureLimits {
                snapshot: 27,
                ..LIMITS
            },
        )
        .unwrap();
        assert_eq!(
            request
                .with_format(CaptureFormat::F5FileInfo)
                .unwrap_err()
                .code,
            "bigip.capture.request"
        );
    }

    #[test]
    fn f5_fetch_keeps_the_frame_and_applies_both_file_limits() {
        let call = Call::new();
        let runner = Fixture::new();
        let request = request();
        assert_eq!(request.format(), CaptureFormat::Classic);
        assert_eq!(request.file_bytes(), 104);
        let request = request.with_format(CaptureFormat::F5FileInfo).unwrap();
        assert_eq!(request.format(), CaptureFormat::F5FileInfo);
        assert_eq!(request.file_bytes(), 184);
        let mut bytes = ethernet_capture();
        bytes.splice(24..24, file_info_record());
        let size = u64::try_from(bytes.len()).unwrap();
        runner.bytes.replace(bytes.clone());
        let run = capture("east", &call, &member(), request.clone(), Some(&runner)).unwrap();
        assert_eq!(
            run.fetch(&call, size - 1).unwrap_err().code,
            "bigip.capture.limit"
        );
        assert_eq!(&*runner.calls.borrow(), &["capture"]);
        assert_eq!(run.fetch(&call, size).unwrap().bytes, bytes);

        let runner = Fixture::new();
        runner.bytes.replace(vec![0; 185]);
        let error = capture("east", &call, &member(), request, Some(&runner)).unwrap_err();
        assert_eq!(error.code, "bigip.capture.receipt");
        assert_eq!(&*runner.calls.borrow(), &["capture"]);
    }

    #[test]
    fn a_mismatched_closed_receipt_neither_fetches_nor_removes() {
        let runner = Fixture {
            alternate_boot: true,
            ..Fixture::new()
        };
        let call = Call::new();
        let problem = capture("east", &call, &member(), request(), Some(&runner)).unwrap_err();
        assert_eq!(problem.code, "bigip.capture.receipt");
        assert_eq!(problem.delivery, Delivery::MaybeDelivered);
        assert!(runner.file.borrow().is_some());
        assert_eq!(&*runner.calls.borrow(), &["capture"]);
    }

    #[test]
    fn existing_output_is_not_replaced() {
        let call = Call::new();
        let runner = Fixture::new();
        let run = capture("east", &call, &member(), request(), Some(&runner)).unwrap();
        let conflict = capture("east", &call, &member(), request(), Some(&runner)).unwrap_err();
        assert_eq!(conflict.class, Class::Conflict);
        assert_eq!(runner.file.borrow().as_ref(), Some(run.receipt()));
    }
}
