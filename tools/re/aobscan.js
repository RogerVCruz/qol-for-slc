// Read-only AOB scanner for a PE file on disk.
// Usage: node aobscan.js <exe> <signatures.json> [out.json]
// signatures.json: [{ name, pattern, kind: "rip"|"direct", disp_off?, insn_len?, expect_rva?, adjust? }]
//  - rip:    target = match + insn_len + int32(match + disp_off)   (static/global address)
//  - direct: target = match + (adjust || 0)                          (code address)
"use strict";
const fs = require("fs");

const [exePath, sigPath, outPath] = process.argv.slice(2);
const buf = fs.readFileSync(exePath);
const sigs = JSON.parse(fs.readFileSync(sigPath, "utf8"));

// --- PE sections ---------------------------------------------------------
const pe = buf.readUInt32LE(0x3c);
const nsec = buf.readUInt16LE(pe + 6);
const optSize = buf.readUInt16LE(pe + 20);
const imageBase = buf.readBigUInt64LE(pe + 24 + 24);
const sections = [];
for (let i = 0, s = pe + 24 + optSize; i < nsec; i++, s += 40) {
  sections.push({
    name: buf.toString("latin1", s, s + 8).replace(/\0+$/, ""),
    vsize: buf.readUInt32LE(s + 8), rva: buf.readUInt32LE(s + 12),
    rawSize: buf.readUInt32LE(s + 16), raw: buf.readUInt32LE(s + 20),
    exec: (buf.readUInt32LE(s + 36) & 0x20000000) !== 0, index: i,
  });
}
const secOfRva = (rva) => sections.find((s) => rva >= s.rva && rva < s.rva + Math.max(s.vsize, s.rawSize));
const secLabel = (s) => (s ? `${s.name}#${s.index}` : "none");
const offToRva = (off) => {
  const s = sections.find((s) => off >= s.raw && off < s.raw + s.rawSize);
  return s ? off - s.raw + s.rva : null;
};
const hex = (n) => "0x" + n.toString(16);

// --- pattern matching ----------------------------------------------------
function parse(pattern) {
  const toks = pattern.trim().split(/\s+/);
  return { bytes: toks.map((t) => (t.startsWith("?") ? 0 : parseInt(t, 16))), mask: toks.map((t) => !t.startsWith("?")) };
}

// Anchor on the longest fully-known run, verify the rest.
function scan({ bytes, mask }, ranges) {
  let best = { start: 0, len: 0 };
  for (let i = 0; i < bytes.length;) {
    if (!mask[i]) { i++; continue; }
    let j = i; while (j < bytes.length && mask[j]) j++;
    if (j - i > best.len) best = { start: i, len: j - i };
    i = j;
  }
  if (best.len === 0) throw new Error("pattern has no fixed bytes");
  const anchor = Buffer.from(bytes.slice(best.start, best.start + best.len));
  const hits = [];
  for (const [lo, hi] of ranges) {
    let from = lo + best.start;
    for (;;) {
      const at = buf.indexOf(anchor, from);
      if (at < 0 || at + best.len > hi) break;
      const m = at - best.start;
      let ok = m >= lo && m + bytes.length <= hi;
      for (let k = 0; ok && k < bytes.length; k++) if (mask[k] && buf[m + k] !== bytes[k]) ok = false;
      if (ok) hits.push(m);
      from = at + 1;
    }
  }
  return hits;
}

const execRanges = sections.filter((s) => s.exec).map((s) => [s.raw, s.raw + s.rawSize]);
const results = [];
for (const sig of sigs) {
  const t0 = Date.now();
  const hits = scan(parse(sig.pattern), sig.all_sections ? [[0, buf.length]] : execRanges);
  const matches = hits.slice(0, 8).map((off) => {
    const rva = offToRva(off);
    const r = { match_rva: hex(rva), match_section: secLabel(secOfRva(rva)) };
    if (sig.kind === "rip") {
      const disp = buf.readInt32LE(off + sig.disp_off);
      const target = rva + sig.insn_len + disp;
      Object.assign(r, { target_rva: hex(target), target_section: secLabel(secOfRva(target)) });
    } else if (sig.kind === "direct") {
      r.target_rva = hex(rva + (sig.adjust || 0));
    }
    return r;
  });
  const targets = [...new Set(matches.map((m) => m.target_rva))];
  const res = {
    name: sig.name, pattern: sig.pattern, kind: sig.kind, count: hits.length,
    distinct_targets: targets, matches,
    expect_rva: sig.expect_rva || null,
    agrees: sig.expect_rva ? targets.length === 1 && targets[0] === sig.expect_rva.toLowerCase() : null,
    ms: Date.now() - t0,
  };
  results.push(res);
  console.log(`${res.name.padEnd(28)} count=${String(res.count).padStart(3)} targets=${targets.join(",") || "-"} expect=${res.expect_rva || "-"} ${res.agrees === null ? "" : res.agrees ? "AGREES" : "DIFFERS"}`);
}
console.log(`image_base=${hex(Number(imageBase))} exec_sections=${sections.filter((s) => s.exec).map(secLabel).join(",")}`);
if (outPath) fs.writeFileSync(outPath, JSON.stringify({ exe: exePath, image_base: hex(Number(imageBase)), results }, null, 1));
