use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryMapping {
    pub start: u64,
    pub end: u64,
    pub perms: String,
    pub file_offset: u64,
    pub path: String,
}

impl MemoryMapping {
    pub fn contains(&self, addr: u64) -> bool {
        addr >= self.start && addr < self.end
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolEntry {
    pub name: String,
    pub addr: u64,
    pub size: u64,
    pub module: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub line: u32,
}

pub trait AddressSpaceReader {
    fn read_bytes(&self, addr: u64, len: usize) -> CoreResult<Vec<u8>>;
    fn mappings(&self) -> &[MemoryMapping];
    fn symbols(&self) -> &[SymbolEntry];

    fn pointer_size(&self) -> usize {
        8
    }

    fn read_u8(&self, addr: u64) -> CoreResult<u8> {
        let bytes = self.read_bytes(addr, 1)?;
        Ok(bytes[0])
    }

    fn read_u16_le(&self, addr: u64) -> CoreResult<u16> {
        let bytes = self.read_bytes(addr, 2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn read_u32_le(&self, addr: u64) -> CoreResult<u32> {
        let bytes = self.read_bytes(addr, 4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn read_i32_le(&self, addr: u64) -> CoreResult<i32> {
        let bytes = self.read_bytes(addr, 4)?;
        Ok(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn read_u64_le(&self, addr: u64) -> CoreResult<u64> {
        let bytes = self.read_bytes(addr, 8)?;
        let arr: [u8; 8] = bytes
            .try_into()
            .map_err(|_| CoreError::MemoryOutOfBounds { addr, len: 8 })?;
        Ok(u64::from_le_bytes(arr))
    }

    fn read_i64_le(&self, addr: u64) -> CoreResult<i64> {
        let bytes = self.read_bytes(addr, 8)?;
        let arr: [u8; 8] = bytes
            .try_into()
            .map_err(|_| CoreError::MemoryOutOfBounds { addr, len: 8 })?;
        Ok(i64::from_le_bytes(arr))
    }

    fn read_f64_le(&self, addr: u64) -> CoreResult<f64> {
        let bytes = self.read_bytes(addr, 8)?;
        let arr: [u8; 8] = bytes
            .try_into()
            .map_err(|_| CoreError::MemoryOutOfBounds { addr, len: 8 })?;
        Ok(f64::from_le_bytes(arr))
    }

    fn read_cstr(&self, addr: u64, max_len: usize) -> CoreResult<String> {
        let mut out = Vec::new();
        let mut cur = addr;
        while out.len() < max_len {
            let chunk_len = std::cmp::min(64, max_len - out.len());
            let bytes = match self.read_bytes(cur, chunk_len) {
                Ok(b) => b,
                Err(_) => {
                    // Near a region or page boundary, fall back to single-byte reads.
                    let b = self.read_bytes(cur, 1)?;
                    if b[0] == 0 {
                        return Ok(String::from_utf8_lossy(&out).into_owned());
                    }
                    out.push(b[0]);
                    cur = cur.saturating_add(1);
                    continue;
                }
            };
            if let Some(pos) = bytes.iter().position(|&b| b == 0) {
                out.extend_from_slice(&bytes[..pos]);
                return Ok(String::from_utf8_lossy(&out).into_owned());
            }
            out.extend_from_slice(&bytes);
            cur = cur.saturating_add(chunk_len as u64);
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    fn find_mapping(&self, addr: u64) -> Option<&MemoryMapping> {
        self.mappings().iter().find(|m| m.contains(addr))
    }

    fn find_symbol_by_name(&self, name: &str) -> Option<&SymbolEntry> {
        self.symbols().iter().find(|s| s.name == name)
    }

    fn find_symbol_by_addr(&self, addr: u64) -> Option<&SymbolEntry> {
        self.symbols().iter().find(|s| {
            let end = if s.size == 0 {
                s.addr.saturating_add(1)
            } else {
                s.addr.saturating_add(s.size)
            };
            addr >= s.addr && addr < end
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotRegion {
    pub base_addr: u64,
    pub data_hex: String,
}

impl SnapshotRegion {
    pub fn from_bytes(base_addr: u64, bytes: &[u8]) -> Self {
        Self {
            base_addr,
            data_hex: hex::encode(bytes),
        }
    }

    pub fn decoded_bytes(&self) -> CoreResult<Vec<u8>> {
        let stripped = self.data_hex.strip_prefix("0x").unwrap_or(&self.data_hex);
        Ok(hex::decode(stripped)?)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SnapshotAddressSpace {
    pub regions: Vec<SnapshotRegion>,
    #[serde(default)]
    pub mappings: Vec<MemoryMapping>,
    #[serde(default)]
    pub symbols: Vec<SymbolEntry>,
    #[serde(skip)]
    cached_regions: Vec<(u64, Vec<u8>)>,
}

impl SnapshotAddressSpace {
    pub fn new(
        regions: Vec<SnapshotRegion>,
        mappings: Vec<MemoryMapping>,
        symbols: Vec<SymbolEntry>,
    ) -> CoreResult<Self> {
        let mut space = Self {
            regions,
            mappings,
            symbols,
            cached_regions: Vec::new(),
        };
        space.hydrate()?;
        Ok(space)
    }

    pub fn hydrate(&mut self) -> CoreResult<()> {
        self.cached_regions.clear();
        for region in &self.regions {
            let bytes = region.decoded_bytes()?;
            self.cached_regions.push((region.base_addr, bytes));
        }
        self.cached_regions.sort_by_key(|(base, _)| *base);
        Ok(())
    }

    pub fn insert_bytes(&mut self, base_addr: u64, bytes: Vec<u8>) {
        self.regions
            .push(SnapshotRegion::from_bytes(base_addr, &bytes));
        self.cached_regions.push((base_addr, bytes));
        self.cached_regions.sort_by_key(|(base, _)| *base);
    }

    fn ensure_hydrated(&self) -> CoreResult<Vec<(u64, Vec<u8>)>> {
        if !self.cached_regions.is_empty() || self.regions.is_empty() {
            return Ok(self.cached_regions.clone());
        }
        let mut decoded = Vec::with_capacity(self.regions.len());
        for region in &self.regions {
            decoded.push((region.base_addr, region.decoded_bytes()?));
        }
        Ok(decoded)
    }
}

impl AddressSpaceReader for SnapshotAddressSpace {
    fn read_bytes(&self, addr: u64, len: usize) -> CoreResult<Vec<u8>> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let end = addr
            .checked_add(len as u64)
            .ok_or(CoreError::MemoryOutOfBounds { addr, len })?;

        if !self.cached_regions.is_empty() {
            for (base, data) in &self.cached_regions {
                let region_end = base.saturating_add(data.len() as u64);
                if addr >= *base && end <= region_end {
                    let start_off = (addr - *base) as usize;
                    return Ok(data[start_off..start_off + len].to_vec());
                }
            }
            return Err(CoreError::MemoryOutOfBounds { addr, len });
        }

        let decoded = self.ensure_hydrated()?;
        for (base, data) in decoded {
            let region_end = base.saturating_add(data.len() as u64);
            if addr >= base && end <= region_end {
                let start_off = (addr - base) as usize;
                return Ok(data[start_off..start_off + len].to_vec());
            }
        }
        Err(CoreError::MemoryOutOfBounds { addr, len })
    }

    fn mappings(&self) -> &[MemoryMapping] {
        &self.mappings
    }

    fn symbols(&self) -> &[SymbolEntry] {
        &self.symbols
    }
}
