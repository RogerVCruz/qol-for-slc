//! A copy of the game image's sections, addressed by RVA.
//!
//! Built either from the running module (startup) or from the exe file on
//! disk (tests), so signature and RTTI code is tested against the real
//! `eldenring.exe` exactly as it runs in the game.

use super::mem;

#[derive(Debug)]
pub struct Section {
    pub name: String,
    pub rva: u32,
    pub data: Vec<u8>,
    pub executable: bool,
}

#[derive(Debug)]
pub struct Image {
    /// Address the RVAs are relative to: the module base at runtime, the
    /// preferred image base for a file.
    pub base: u64,
    pub sections: Vec<Section>,
    /// Pages that could not be read when copying from memory.
    pub unreadable_pages: usize,
}

struct Header {
    name: String,
    virtual_size: u32,
    rva: u32,
    raw_size: u32,
    raw_offset: u32,
    executable: bool,
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

/// Parse the image base and section table from the first bytes of a PE32+.
fn parse_headers(h: &[u8]) -> Result<(u64, Vec<Header>), String> {
    if h.get(0..2) != Some(b"MZ") {
        return Err("no MZ header".into());
    }
    let pe = u32_at(h, 0x3c).ok_or("truncated header")? as usize;
    if h.get(pe..pe + 4) != Some(b"PE\0\0") {
        return Err("no PE signature".into());
    }
    let count = u16_at(h, pe + 6).ok_or("truncated header")? as usize;
    let opt_size = u16_at(h, pe + 20).ok_or("truncated header")? as usize;
    if u16_at(h, pe + 24) != Some(0x20b) {
        return Err("not a PE32+ image".into());
    }
    let base = u64_at(h, pe + 24 + 24).ok_or("truncated header")?;
    let mut sections = Vec::with_capacity(count);
    for i in 0..count {
        let s = pe + 24 + opt_size + i * 40;
        let raw_name = h.get(s..s + 8).ok_or("truncated section table")?;
        let name = String::from_utf8_lossy(raw_name).trim_end_matches('\0').to_owned();
        sections.push(Header {
            name,
            virtual_size: u32_at(h, s + 8).ok_or("truncated section table")?,
            rva: u32_at(h, s + 12).ok_or("truncated section table")?,
            raw_size: u32_at(h, s + 16).ok_or("truncated section table")?,
            raw_offset: u32_at(h, s + 20).ok_or("truncated section table")?,
            executable: u32_at(h, s + 36).ok_or("truncated section table")? & 0x2000_0000 != 0,
        });
    }
    Ok((base, sections))
}

const WANTED: &[&str] = &[".text", ".rdata", ".data"];

impl Image {
    /// From exe bytes on disk (file layout). Keeps only the sections the
    /// scanners need.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn from_file(bytes: &[u8]) -> Result<Image, String> {
        let (base, headers) = parse_headers(bytes)?;
        let sections = headers
            .into_iter()
            .filter(|h| WANTED.contains(&h.name.as_str()) || h.executable)
            .map(|h| {
                let start = h.raw_offset as usize;
                let end = (start + h.raw_size as usize).min(bytes.len());
                Section { name: h.name, rva: h.rva, data: bytes.get(start..end).unwrap_or_default().to_vec(), executable: h.executable }
            })
            .collect();
        Ok(Image { base, sections, unreadable_pages: 0 })
    }

    /// From the module loaded at `base` (memory layout). Unreadable pages
    /// are left zeroed and counted instead of failing the whole copy.
    pub fn from_module(base: usize) -> Result<Image, String> {
        let mut head = vec![0u8; 0x1000];
        if !mem::read_into(base, &mut head) {
            return Err("cannot read module headers".into());
        }
        let (_, headers) = parse_headers(&head)?;
        let mut unreadable_pages = 0;
        let mut sections = Vec::new();
        for h in headers.into_iter().filter(|h| WANTED.contains(&h.name.as_str()) || h.executable) {
            let mut data = vec![0u8; h.virtual_size as usize];
            for (i, page) in data.chunks_mut(0x1000).enumerate() {
                if !mem::read_into(base + h.rva as usize + i * 0x1000, page) {
                    page.fill(0);
                    unreadable_pages += 1;
                }
            }
            sections.push(Section { name: h.name, rva: h.rva, data, executable: h.executable });
        }
        Ok(Image { base: base as u64, sections, unreadable_pages })
    }

    pub fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Section> {
        self.sections.iter().filter(move |s| s.name == name)
    }

    pub fn section_of(&self, rva: u32) -> Option<&Section> {
        self.sections.iter().find(|s| rva >= s.rva && ((rva - s.rva) as usize) < s.data.len())
    }

    pub fn read_i32(&self, rva: u32) -> Option<i32> {
        let s = self.section_of(rva)?;
        let o = (rva - s.rva) as usize;
        Some(i32::from_le_bytes(s.data.get(o..o + 4)?.try_into().ok()?))
    }
}
