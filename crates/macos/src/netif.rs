//! Interface byte counters (`NET_RT_IFLIST2`, 64-bit), the primary interface (SystemConfiguration)
//! and its IPv4 address (`getifaddrs`).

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

/// Reads every interface with its 64-bit counters. Empty on failure.
pub fn read_counters() -> Vec<IfaceCounters> {
    let mut mib = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, libc::NET_RT_IFLIST2, 0];
    let mut len = 0usize;
    // SAFETY: querying the required buffer length; no output buffer is passed.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            std::ptr::null_mut(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || len == 0 {
        return Vec::new();
    }
    // Interfaces can appear between the two calls; a little slack avoids a retry loop.
    len += len / 8;
    let mut buf = vec![0u8; len];
    // SAFETY: `buf` has `len` writable bytes; the kernel writes at most `len` bytes and reports
    // the real length back in `len`.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return Vec::new();
    }
    parse_iflist(&buf[..len.min(buf.len())])
}

/// Walks the `if_msghdr2` records (`RTM_IFINFO2`) in a `NET_RT_IFLIST2` buffer.
fn parse_iflist(buf: &[u8]) -> Vec<IfaceCounters> {
    let mut out = Vec::new();
    let header_len = std::mem::size_of::<libc::if_msghdr>();
    let mut offset = 0usize;
    while offset + header_len <= buf.len() {
        // SAFETY: `read_unaligned` of the fixed-size header prefix; the record length is taken
        // from it and validated below before we read the full `if_msghdr2`.
        let msglen =
            unsafe { std::ptr::read_unaligned(buf.as_ptr().add(offset).cast::<libc::if_msghdr>()) }
                .ifm_msglen as usize;
        if msglen == 0 || offset + msglen > buf.len() {
            break;
        }
        let record = &buf[offset..offset + msglen];
        if msglen >= std::mem::size_of::<libc::if_msghdr2>() && is_ifinfo2(record) {
            // SAFETY: the record is at least `size_of::<if_msghdr2>()` bytes and has been
            // checked to be an RTM_IFINFO2 message; `read_unaligned` tolerates any alignment.
            let hdr =
                unsafe { std::ptr::read_unaligned(record.as_ptr().cast::<libc::if_msghdr2>()) };
            if let Some(name) = index_name(u32::from(hdr.ifm_index)) {
                out.push(IfaceCounters {
                    name,
                    rx_bytes: hdr.ifm_data.ifi_ibytes,
                    tx_bytes: hdr.ifm_data.ifi_obytes,
                });
            }
        }
        offset += msglen;
    }
    out
}

fn is_ifinfo2(record: &[u8]) -> bool {
    // ifm_type is the byte after ifm_version (both u8) following the u16 length.
    record.get(3).copied() == Some(libc::RTM_IFINFO2 as u8)
}

fn index_name(index: u32) -> Option<String> {
    let mut buf = [0 as libc::c_char; libc::IF_NAMESIZE];
    // SAFETY: `buf` has IF_NAMESIZE bytes, which is what `if_indextoname` requires.
    let p = unsafe { libc::if_indextoname(index, buf.as_mut_ptr()) };
    if p.is_null() {
        return None;
    }
    // SAFETY: on success `if_indextoname` wrote a NUL-terminated name into `buf`.
    let name = unsafe { CStr::from_ptr(buf.as_ptr()) };
    name.to_str().ok().map(str::to_owned)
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
