//! MSVC x64 RTTI: find a class's vtable from its name.
//!
//! `.?AVName@Ns@@` (TypeDescriptor, in .data) <- CompleteObjectLocator (in
//! .rdata, holds the TypeDescriptor RVA) <- vtable[-1] (absolute address of
//! the locator). Knowing the vtable lets us check the type of any object
//! pointer before trusting the offsets we read through it.

use std::collections::HashMap;

use super::pe::Image;

fn find_all(hay: &[u8], needle: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    if needle.is_empty() || hay.len() < needle.len() {
        return out;
    }
    let mut i = 0;
    while let Some(p) = hay[i..].windows(needle.len()).position(|w| w == needle) {
        out.push(i + p);
        i += p + 1;
    }
    out
}

/// Vtable RVAs (primary base, `this` offset 0) for `classes`, given as
/// `Name@Namespace` (for example `PlayerIns@CS`). Missing classes are absent
/// from the result.
pub fn vtables(image: &Image, classes: &[&str]) -> HashMap<String, u32> {
    // 1. TypeDescriptor RVA for each class (the name sits 0x10 into it).
    let mut td_to_class: HashMap<u32, &str> = HashMap::new();
    for &class in classes {
        let needle = format!(".?AV{class}@@\0");
        'found: for s in image.named(".data") {
            if let Some(&at) = find_all(&s.data, needle.as_bytes()).first() {
                td_to_class.insert(s.rva + at as u32 - 0x10, class);
                break 'found;
            }
        }
    }

    // 2. CompleteObjectLocators: signature 1, offset 0, TypeDescriptor RVA at
    //    +0x0C, own RVA at +0x14. They are 4-byte aligned.
    let mut col_to_class: HashMap<u32, &str> = HashMap::new();
    for s in image.named(".rdata") {
        let d = &s.data;
        let mut o = 0usize;
        while o + 0x18 <= d.len() {
            let td = u32::from_le_bytes(d[o + 0x0c..o + 0x10].try_into().unwrap());
            if let Some(&class) = td_to_class.get(&td) {
                let sig = u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
                let this_off = u32::from_le_bytes(d[o + 4..o + 8].try_into().unwrap());
                let me = u32::from_le_bytes(d[o + 0x14..o + 0x18].try_into().unwrap());
                let col_rva = s.rva + o as u32;
                if sig == 1 && this_off == 0 && me == col_rva {
                    col_to_class.insert(col_rva, class);
                }
            }
            o += 4;
        }
    }

    // 3. vtable[-1] holds the locator's absolute address; vtables are 8-aligned.
    let mut out = HashMap::new();
    for s in image.named(".rdata") {
        let d = &s.data;
        let mut o = 0usize;
        while o + 8 <= d.len() {
            let v = u64::from_le_bytes(d[o..o + 8].try_into().unwrap());
            if let Some(rva) = v.checked_sub(image.base).filter(|r| *r <= u32::MAX as u64)
                && let Some(&class) = col_to_class.get(&(rva as u32))
            {
                out.entry(class.to_owned()).or_insert(s.rva + o as u32 + 8);
            }
            o += 8;
        }
    }
    out
}
