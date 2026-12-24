//! AppleSMC temperature sensors. Keys are enumerated once at startup; each tick only reads
//! the cached `flt ` keys, using their cached sizes.

use crate::iokit::{IoConnection, matching_services};
use crate::rates::average_temp;

/// `SMCKeyData_t` as used by the `AppleSMC` user client (selector 2). Field layout matches the
/// kernel interface, so it must stay `repr(C)` and exactly 80 bytes.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct KeyData {
    key: u32,
    vers: Version,
    limits: Limits,
    info: KeyInfo,
    result: u8,
    status: u8,
    data8: u8,
    data32: u32,
    bytes: [u8; 32],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Version {
    major: u8,
    minor: u8,
    build: u8,
    reserved: u8,
    release: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Limits {
    version: u16,
    length: u16,
    cpu: u32,
    gpu: u32,
    mem: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct KeyInfo {
    size: u32,
    kind: u32,
    attributes: u8,
}

const _: () = assert!(std::mem::size_of::<KeyData>() == 80);

const SMC_CMD_READ_BYTES: u8 = 5;
const SMC_CMD_READ_INDEX: u8 = 8;
const SMC_CMD_READ_KEYINFO: u8 = 9;
const SMC_SELECTOR: u32 = 2;
const TYPE_FLT: u32 = u32::from_be_bytes(*b"flt ");

/// Temperature group a sensor belongs to, by key prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Efficiency,
    Performance,
    Gpu,
}

#[derive(Clone, Copy, Debug)]
struct TempKey {
    key: u32,
    size: u32,
    group: Group,
}

#[derive(Debug)]
pub struct Smc {
    conn: IoConnection,
    keys: Vec<TempKey>,
}

/// Averages of the plausible sensors in each group. `None` when a group has no usable sensor.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Temps {
    pub efficiency: Option<f32>,
    pub performance: Option<f32>,
    pub gpu: Option<f32>,
}

impl Smc {
    /// Opens AppleSMC and enumerates the `Te*`, `Tp*`, `Tg*` float sensors. `None` when the
    /// service is missing or refuses the connection.
    pub fn open() -> Option<Self> {
        let service = matching_services(c"AppleSMC")?.next()?;
        let conn = IoConnection::open(&service, 0)?;
        let mut smc = Self {
            conn,
            keys: Vec::new(),
        };
        smc.keys = smc.enumerate();
        Some(smc)
    }

    /// Reads the cached sensors. Sensors that fail to read are skipped.
    pub fn read_temps(&self) -> Temps {
        let mut eff = Vec::new();
        let mut perf = Vec::new();
        let mut gpu = Vec::new();
        for k in &self.keys {
            let Some(v) = self.read_float(k) else {
                continue;
            };
            match k.group {
                Group::Efficiency => eff.push(v),
                Group::Performance => perf.push(v),
                Group::Gpu => gpu.push(v),
            }
        }
        Temps {
            efficiency: average_temp(eff),
            performance: average_temp(perf),
            gpu: average_temp(gpu),
        }
    }

    fn call(&self, input: &KeyData) -> Option<KeyData> {
        let mut out = KeyData::default();
        self.conn
            .call_struct(SMC_SELECTOR, input, &mut out)
            .then_some(out)
    }

    /// Key info (size and type) for `key`.
    fn key_info(&self, key: u32) -> Option<KeyInfo> {
        let req = KeyData {
            key,
            data8: SMC_CMD_READ_KEYINFO,
            ..Default::default()
        };
        self.call(&req).map(|r| r.info)
    }

    fn read_float(&self, k: &TempKey) -> Option<f32> {
        let req = KeyData {
            key: k.key,
            info: KeyInfo {
                size: k.size,
                ..Default::default()
            },
            data8: SMC_CMD_READ_BYTES,
            ..Default::default()
        };
        let out = self.call(&req)?;
        let bytes = out.bytes.get(..4)?;
        let v = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        v.is_finite().then_some(v)
    }

    /// Walks every SMC key once and keeps the temperature floats.
    fn enumerate(&self) -> Vec<TempKey> {
        let Some(count) = self.key_count() else {
            return Vec::new();
        };
        let mut keys = Vec::new();
        for index in 0..count {
            let req = KeyData {
                data8: SMC_CMD_READ_INDEX,
                data32: index,
                ..Default::default()
            };
            let Some(key) = self.call(&req).map(|r| r.key) else {
                continue;
            };
            let name = key_name(key);
            let group = match &name[..2] {
                b"Te" => Group::Efficiency,
                b"Tp" => Group::Performance,
                b"Tg" => Group::Gpu,
                _ => continue,
            };
            let Some(info) = self.key_info(key) else {
                continue;
            };
            if info.kind == TYPE_FLT && info.size == 4 {
                keys.push(TempKey {
                    key,
                    size: info.size,
                    group,
                });
            }
        }
        keys
    }

    /// Number of SMC keys, from the `#KEY` key (big-endian u32).
    fn key_count(&self) -> Option<u32> {
        let info = self.key_info(u32::from_be_bytes(*b"#KEY"))?;
        let req = KeyData {
            key: u32::from_be_bytes(*b"#KEY"),
            info: KeyInfo {
                size: info.size,
                ..Default::default()
            },
            data8: SMC_CMD_READ_BYTES,
            ..Default::default()
        };
        let out = self.call(&req)?;
        Some(u32::from_be_bytes([
            out.bytes[0],
            out.bytes[1],
            out.bytes[2],
            out.bytes[3],
        ]))
    }
}

fn key_name(key: u32) -> [u8; 4] {
    key.to_be_bytes()
}
