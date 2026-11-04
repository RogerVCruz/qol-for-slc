//! AOB (array of bytes) signature scanning over executable sections.

use super::pe::Image;

#[derive(Debug, Clone)]
pub struct Pattern {
    bytes: Vec<u8>,
    mask: Vec<bool>,
}

impl Pattern {
    /// `"48 8B 05 ?? ?? ?? ??"`: hex bytes, `??` (or `?`) for any byte.
    pub fn parse(text: &str) -> Result<Pattern, String> {
        let mut bytes = Vec::new();
        let mut mask = Vec::new();
        for tok in text.split_whitespace() {
            if tok.starts_with('?') {
                bytes.push(0);
                mask.push(false);
            } else {
                bytes.push(u8::from_str_radix(tok, 16).map_err(|_| format!("bad token {tok:?} in pattern"))?);
                mask.push(true);
            }
        }
        if !mask.iter().any(|&m| m) {
            return Err("pattern has no fixed bytes".into());
        }
        Ok(Pattern { bytes, mask })
    }

    fn matches_at(&self, hay: &[u8], at: usize) -> bool {
        hay.get(at..at + self.bytes.len())
            .is_some_and(|w| w.iter().zip(&self.bytes).zip(&self.mask).all(|((h, b), m)| !m || h == b))
    }
}

/// RVAs of every match in the image's executable sections.
pub fn find_all(image: &Image, pattern: &Pattern) -> Vec<u32> {
    // Anchor on the first fixed byte; check the full pattern only there.
    let anchor = pattern.mask.iter().position(|&m| m).unwrap_or(0);
    let first = pattern.bytes[anchor];
    let mut hits = Vec::new();
    for s in image.sections.iter().filter(|s| s.executable) {
        let data = &s.data;
        if data.len() < pattern.bytes.len() {
            continue;
        }
        let last_start = data.len() - pattern.bytes.len();
        let mut i = anchor;
        while let Some(off) = data.get(i..=last_start + anchor).and_then(|w| w.iter().position(|&b| b == first)) {
            let start = i + off - anchor;
            if pattern.matches_at(data, start) {
                hits.push(s.rva + start as u32);
            }
            i += off + 1;
        }
    }
    hits
}

/// A signature whose match contains a RIP-relative operand pointing at a
/// global (for example `mov rax, [rip+disp32]`).
#[derive(Debug, Clone, Copy)]
pub struct RipSignature {
    pub name: &'static str,
    pub pattern: &'static str,
    /// Offset of the disp32 inside the match.
    pub disp_offset: u32,
    /// Length of the instruction holding it (the disp is relative to its end).
    pub insn_len: u32,
}

/// Resolve a RIP signature to the RVA of its target. All matches must agree
/// on one target, otherwise the signature is considered ambiguous.
pub fn resolve_rip(image: &Image, sig: &RipSignature) -> Result<u32, String> {
    let pattern = Pattern::parse(sig.pattern)?;
    let hits = find_all(image, &pattern);
    if hits.is_empty() {
        return Err(format!("{}: signature not found", sig.name));
    }
    let mut targets: Vec<u32> = hits
        .iter()
        .filter_map(|&m| {
            let disp = image.read_i32(m + sig.disp_offset)?;
            Some((m as i64 + sig.insn_len as i64 + disp as i64) as u32)
        })
        .collect();
    targets.sort_unstable();
    targets.dedup();
    match targets.as_slice() {
        [one] => Ok(*one),
        [] => Err(format!("{}: matches could not be decoded", sig.name)),
        many => Err(format!("{}: {} matches point to {} different targets", sig.name, hits.len(), many.len())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::pe::Section;

    fn image(code: &[u8]) -> Image {
        Image {
            base: 0x1_4000_0000,
            sections: vec![Section { name: ".text".into(), rva: 0x1000, data: code.to_vec(), executable: true }],
            unreadable_pages: 0,
        }
    }

    #[test]
    fn wildcards_and_rip_resolution() {
        // 0x1000: nop; 0x1001: mov rax, [rip + 0x10]  (7 bytes) -> target 0x1001 + 7 + 0x10
        let code = [0x90, 0x48, 0x8B, 0x05, 0x10, 0x00, 0x00, 0x00, 0x48, 0x85, 0xC0];
        let img = image(&code);
        let pat = Pattern::parse("48 8B 05 ?? ?? ?? ?? 48 85 C0").unwrap();
        assert_eq!(find_all(&img, &pat), vec![0x1001]);
        let sig = RipSignature { name: "t", pattern: "48 8B 05 ?? ?? ?? ?? 48 85 C0", disp_offset: 3, insn_len: 7 };
        assert_eq!(resolve_rip(&img, &sig), Ok(0x1001 + 7 + 0x10));
    }

    #[test]
    fn bad_patterns_are_rejected() {
        assert!(Pattern::parse("?? ??").is_err());
        assert!(Pattern::parse("48 ZZ").is_err());
    }

    #[test]
    fn disagreeing_matches_are_ambiguous() {
        let code = [0x48, 0x8B, 0x05, 0x10, 0, 0, 0, 0x48, 0x8B, 0x05, 0x20, 0, 0, 0];
        let sig = RipSignature { name: "t", pattern: "48 8B 05 ?? ?? ?? ??", disp_offset: 3, insn_len: 7 };
        assert!(resolve_rip(&image(&code), &sig).unwrap_err().contains("different targets"));
    }
}
