//! Interface byte counters (the interface MIB, `IFMIB_IFDATA`, 64-bit), the primary interface
//! (SystemConfiguration) and its IPv4 address (`getifaddrs`).
//!
//! `NET_RT_IFLIST2` is deliberately not used: without Apple's private entitlement the kernel
//! truncates its byte counters to 32 bits, which makes totals and rates wrong.

use std::collections::HashMap;
use std::ffi::CStr;
use std::sync::Arc;

use core_foundation::base::{CFType, TCFType};
use core_foundation::string::CFString;

use crate::cf::{as_array, as_dict, as_string, dict_get, wrap_create};
use crate::ffi;
use crate::rates::{bytes_per_sec, physical_interface, saturating_delta};

/// Cumulative 64-bit counters of one interface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IfaceCounters {
    pub name: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

/// `IFMIB_IFDATA` selects the per-interface table of the `PF_LINK` MIB (`net/if_mib.h`).
const IFMIB_IFDATA: libc::c_int = 2;
/// `IFDATA_GENERAL` selects the generic statistics of one interface.
const IFDATA_GENERAL: libc::c_int = 1;
/// `NETLINK_GENERIC` is 0 and is the third MIB component for the interface table.
const NETLINK_GENERIC: libc::c_int = 0;

/// `struct if_data64` from `net/if_var.h`. The header packs it with `#pragma pack(4)`, so the
/// 64-bit fields are only 4-byte aligned. `ifi_lastchange` is `timeval32` in this header.
#[repr(C, packed(4))]
#[derive(Clone, Copy)]
#[allow(
    dead_code,
    reason = "mirrors the kernel layout; only the byte counters are read"
)]
struct IfData64 {
    ifi_type: u8,
    ifi_typelen: u8,
    ifi_physical: u8,
    ifi_addrlen: u8,
    ifi_hdrlen: u8,
    ifi_recvquota: u8,
    ifi_xmitquota: u8,
    ifi_unused1: u8,
    ifi_mtu: u32,
    ifi_metric: u32,
    ifi_baudrate: u64,
    ifi_ipackets: u64,
    ifi_ierrors: u64,
    ifi_opackets: u64,
    ifi_oerrors: u64,
    ifi_collisions: u64,
    ifi_ibytes: u64,
    ifi_obytes: u64,
    ifi_imcasts: u64,
    ifi_omcasts: u64,
    ifi_iqdrops: u64,
    ifi_noproto: u64,
    ifi_recvtiming: u32,
    ifi_xmittiming: u32,
    ifi_lastchange: [u32; 2],
}

/// `struct ifmibdata` from `net/if_mib.h`, as returned by the `IFMIB_IFDATA` sysctl.
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(
    dead_code,
    reason = "mirrors the kernel layout; only the name and byte counters are read"
)]
struct IfMibData {
    ifmd_name: [libc::c_char; libc::IF_NAMESIZE],
    ifmd_pcount: u32,
    ifmd_flags: u32,
    ifmd_snd_len: u32,
    ifmd_snd_maxlen: u32,
    ifmd_snd_drops: u32,
    ifmd_filler: [u32; 4],
    ifmd_data: IfData64,
}

// The kernel fills exactly this many bytes; a mismatch would make every read fail.
const _: () = assert!(std::mem::size_of::<IfData64>() == 128);
const _: () = assert!(std::mem::size_of::<IfMibData>() == 180);

/// Reads every interface with its 64-bit counters. Empty on failure.
pub fn read_counters() -> Vec<IfaceCounters> {
    interface_indices()
        .into_iter()
        .filter_map(read_ifmib)
        .collect()
}

/// Kernel index of every interface, from `if_nameindex`.
fn interface_indices() -> Vec<u32> {
    // SAFETY: returns a heap array terminated by an entry with index 0 and a NULL name, or NULL.
    let list = unsafe { libc::if_nameindex() };
    if list.is_null() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut cur = list;
    // SAFETY: walks the terminated array owned by `list`; it is freed exactly once below.
    unsafe {
        while (*cur).if_index != 0 {
            out.push((*cur).if_index);
            cur = cur.add(1);
        }
        libc::if_freenameindex(list);
    }
    out
}

/// Reads one interface through the `IFMIB_IFDATA` sysctl. `None` if the index is gone.
fn read_ifmib(index: u32) -> Option<IfaceCounters> {
    let mut mib = [
        libc::CTL_NET,
        libc::PF_LINK,
        NETLINK_GENERIC,
        IFMIB_IFDATA,
        index as libc::c_int,
        IFDATA_GENERAL,
    ];
    // SAFETY: `IfMibData` is plain integers and arrays of them, so all-zero bytes are valid.
    let mut data: IfMibData = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<IfMibData>();
    // SAFETY: `data` is a writable buffer of `len` bytes; the kernel writes at most `len` bytes
    // and reports the length it produced, which is validated below.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            (&mut data as *mut IfMibData).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || len != std::mem::size_of::<IfMibData>() {
        return None;
    }
    // SAFETY: the kernel NUL-terminates `ifmd_name` within its IFNAMSIZ bytes.
    let name = unsafe { CStr::from_ptr(data.ifmd_name.as_ptr()) }
        .to_str()
        .ok()?
        .to_owned();
    // Copy the packed fields by value; references into a packed struct are not allowed.
    let counters = data.ifmd_data;
    Some(IfaceCounters {
        name,
        rx_bytes: counters.ifi_ibytes,
        tx_bytes: counters.ifi_obytes,
    })
}

/// One tick of interface-level network data.
#[derive(Clone, Debug, Default)]
pub struct NetworkReading {
    pub interface: Option<Arc<str>>,
    pub display_name: Option<Arc<str>>,
    pub ipv4: Option<Arc<str>>,
    /// Sum over physical (`en*`) interfaces, bytes per second. `0` on the first tick.
    pub rx_bps: f64,
    pub tx_bps: f64,
    /// Sum over physical interfaces, bytes since boot.
    pub rx_total: u64,
    pub tx_total: u64,
}

/// Keeps the previous counters, the primary interface handle and cached display names.
pub struct NetInterfaces {
    prev: HashMap<String, (u64, u64)>,
    primary: PrimaryInterface,
    display: HashMap<String, Arc<str>>,
}

impl NetInterfaces {
    pub fn new() -> Self {
        Self {
            prev: HashMap::new(),
            primary: PrimaryInterface::new(),
            display: HashMap::new(),
        }
    }

    /// Reads totals and rates over physical interfaces, plus the primary interface's metadata.
    /// `elapsed_secs` is the measured time since the previous tick, `None` on the first one.
    pub fn read(&mut self, elapsed_secs: Option<f64>) -> NetworkReading {
        let physical: Vec<IfaceCounters> = read_counters()
            .into_iter()
            .filter(|c| physical_interface(&c.name))
            .collect();
        let rx_total = physical.iter().map(|c| c.rx_bytes).sum();
        let tx_total = physical.iter().map(|c| c.tx_bytes).sum();

        let mut rx_bps = 0.0;
        let mut tx_bps = 0.0;
        if let Some(secs) = elapsed_secs {
            for c in &physical {
                if let Some(&(prev_rx, prev_tx)) = self.prev.get(&c.name) {
                    rx_bps += bytes_per_sec(saturating_delta(prev_rx, c.rx_bytes), secs);
                    tx_bps += bytes_per_sec(saturating_delta(prev_tx, c.tx_bytes), secs);
                }
            }
        }
        self.prev = physical
            .into_iter()
            .map(|c| (c.name, (c.rx_bytes, c.tx_bytes)))
            .collect();

        let interface = self.primary_name();
        if let Some(name) = &interface
            && !self.display.contains_key(name)
        {
            self.display = display_names();
        }
        let display_name = interface
            .as_ref()
            .and_then(|n| self.display.get(n).cloned());
        let ipv4 = interface
            .as_deref()
            .and_then(ipv4_of)
            .map(|a| Arc::from(a.as_str()));
        NetworkReading {
            interface: interface.as_deref().map(Arc::from),
            display_name,
            ipv4,
            rx_bps,
            tx_bps,
            rx_total,
            tx_total,
        }
    }

    /// The default-route interface when it is physical, otherwise the first active `en*` with
    /// an IPv4 address.
    fn primary_name(&self) -> Option<String> {
        match self.primary.name() {
            Some(name) if physical_interface(&name) => Some(name),
            _ => active_physical_with_ipv4().into_iter().next(),
        }
    }
}

/// Wraps the SCDynamicStore handle so the sampler can move between threads.
struct StoreHandle(CFType);

// SAFETY: an SCDynamicStore is a Mach-port-backed handle without thread affinity. It is only
// used through `&mut` access of the owning sampler, never from two threads at once.
unsafe impl Send for StoreHandle {}

/// Name of the default-route interface from the dynamic store, if any.
pub struct PrimaryInterface {
    store: Option<StoreHandle>,
}

impl PrimaryInterface {
    pub fn new() -> Self {
        let name = CFString::new("monitor-macos");
        // SAFETY: a NULL allocator and callout/context create a read-only store; the returned
        // reference is owned and wrapped once.
        let store = unsafe {
            wrap_create(ffi::SCDynamicStoreCreate(
                std::ptr::null(),
                name.as_concrete_TypeRef(),
                std::ptr::null(),
                std::ptr::null(),
            ) as core_foundation::base::CFTypeRef)
        };
        Self {
            store: store.map(StoreHandle),
        }
    }

    /// `PrimaryInterface` from `State:/Network/Global/IPv4`.
    pub fn name(&self) -> Option<String> {
        let store = &self.store.as_ref()?.0;
        let key = CFString::new("State:/Network/Global/IPv4");
        // SAFETY: `store` is a live SCDynamicStore; `key` outlives the call; the result is owned.
        let raw = unsafe {
            ffi::SCDynamicStoreCopyValue(
                store.as_CFTypeRef() as *const _,
                key.as_concrete_TypeRef(),
            )
        };
        // SAFETY: the copy function returns an owned reference or null.
        let value = unsafe { wrap_create(raw)? };
        let dict = as_dict(&value)?;
        dict_get(&dict, "PrimaryInterface").and_then(|v| as_string(&v))
    }
}

/// Friendly display names ("Wi-Fi") by BSD name, from SystemConfiguration.
pub fn display_names() -> HashMap<String, Arc<str>> {
    let mut out = HashMap::new();
    // SAFETY: returns an owned array or null.
    let Some(list) = (unsafe { wrap_create(ffi::SCNetworkInterfaceCopyAll() as _) }) else {
        return out;
    };
    let Some(items) = as_array(&list) else {
        return out;
    };
    for i in 0..items.len() {
        let Some(item) = items.get(i) else {
            continue;
        };
        let raw = item.as_CFTypeRef();
        // SAFETY: items of this array are SCNetworkInterfaceRef values, valid while `list` lives.
        let (bsd, display) = unsafe {
            (
                ffi::SCNetworkInterfaceGetBSDName(raw),
                ffi::SCNetworkInterfaceGetLocalizedDisplayName(raw),
            )
        };
        if bsd.is_null() || display.is_null() {
            continue;
        }
        // SAFETY: the "Get" functions return borrowed CFStrings that stay valid while `list` lives;
        // `TCFType::wrap_under_get_rule` retains them for the duration of this conversion.
        let bsd = unsafe { CFString::wrap_under_get_rule(bsd) }.to_string();
        let display = unsafe { CFString::wrap_under_get_rule(display) }.to_string();
        out.insert(bsd, Arc::from(display.as_str()));
    }
    out
}

/// IPv4 address of `name` from `getifaddrs`, if it has one.
pub fn ipv4_of(name: &str) -> Option<String> {
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `getifaddrs` allocates the list; we free it with `freeifaddrs` below.
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return None;
    }
    let mut found = None;
    let mut cur = head;
    while !cur.is_null() {
        // SAFETY: `cur` walks the list owned by `head` until freed below.
        let ifa = unsafe { &*cur };
        cur = ifa.ifa_next;
        if ifa.ifa_addr.is_null() || ifa.ifa_name.is_null() {
            continue;
        }
        // SAFETY: `ifa_name` is a NUL-terminated name owned by the list.
        let ifname = unsafe { CStr::from_ptr(ifa.ifa_name) };
        // SAFETY: `ifa_addr` is non-null and its family is checked before reading the union.
        let family = unsafe { (*ifa.ifa_addr).sa_family } as i32;
        if ifname.to_bytes() != name.as_bytes() || family != libc::AF_INET {
            continue;
        }
        // SAFETY: family is AF_INET, so the address is a `sockaddr_in`.
        let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
        let octets = sin.sin_addr.s_addr.to_ne_bytes();
        found = Some(format!(
            "{}.{}.{}.{}",
            octets[0], octets[1], octets[2], octets[3]
        ));
        break;
    }
    // SAFETY: `head` came from `getifaddrs` and is freed exactly once.
    unsafe { libc::freeifaddrs(head) };
    found
}

/// Names of every physical interface that is up with an IPv4 address, in system order.
pub fn active_physical_with_ipv4() -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: as in `ipv4_of`.
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return names;
    }
    let mut cur = head;
    while !cur.is_null() {
        // SAFETY: walks the list owned by `head`.
        let ifa = unsafe { &*cur };
        cur = ifa.ifa_next;
        if ifa.ifa_addr.is_null() || ifa.ifa_name.is_null() {
            continue;
        }
        // SAFETY: NUL-terminated name owned by the list.
        let Ok(name) = unsafe { CStr::from_ptr(ifa.ifa_name) }.to_str() else {
            continue;
        };
        // SAFETY: the address pointer is non-null and checked before the family read.
        let family = unsafe { (*ifa.ifa_addr).sa_family } as i32;
        let up = (ifa.ifa_flags & libc::IFF_UP as u32) != 0;
        if family == libc::AF_INET
            && up
            && physical_interface(name)
            && !names.iter().any(|n| n == name)
        {
            names.push(name.to_owned());
        }
    }
    // SAFETY: freed exactly once.
    unsafe { libc::freeifaddrs(head) };
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_indexed_interface_is_read_through_the_mib() {
        let indices = interface_indices();
        assert!(!indices.is_empty(), "if_nameindex lists at least lo0");
        let counters = read_counters();
        assert_eq!(
            counters.len(),
            indices.len(),
            "every index must yield counters"
        );
        assert!(
            counters.iter().any(|c| c.name == "lo0"),
            "loopback is always present"
        );
    }

    #[test]
    fn loopback_counters_never_go_backwards() {
        // A 32-bit wrap would show up here as a drop in the cumulative counters.
        let first = read_counters();
        let second = read_counters();
        let lo_first = first.iter().find(|c| c.name == "lo0").expect("lo0");
        let lo_second = second.iter().find(|c| c.name == "lo0").expect("lo0");
        assert!(lo_second.rx_bytes >= lo_first.rx_bytes);
        assert!(lo_second.tx_bytes >= lo_first.tx_bytes);
    }
}
