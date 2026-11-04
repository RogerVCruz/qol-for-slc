// Read-only MSVC x64 RTTI resolver: class name -> TypeDescriptor -> COL(s) -> vtable(s).
// Usage: node rtti.js <exe> <ClassName@Namespace> ...   e.g. ChrCam@CS PlayerIns@CS
"use strict";
const fs = require("fs");
const [exePath, ...names] = process.argv.slice(2);
const buf = fs.readFileSync(exePath);

const pe = buf.readUInt32LE(0x3c);
const nsec = buf.readUInt16LE(pe + 6);
const optSize = buf.readUInt16LE(pe + 20);
const imageBase = buf.readBigUInt64LE(pe + 24 + 24);
const secs = [];
for (let i = 0, s = pe + 24 + optSize; i < nsec; i++, s += 40)
  secs.push({ name: buf.toString("latin1", s, s + 8).replace(/\0+$/, ""), vsize: buf.readUInt32LE(s + 8), rva: buf.readUInt32LE(s + 12), rawSize: buf.readUInt32LE(s + 16), raw: buf.readUInt32LE(s + 20), index: i });
const offToRva = (o) => { const s = secs.find((s) => o >= s.raw && o < s.raw + s.rawSize); return s ? o - s.raw + s.rva : null; };
const rvaToOff = (r) => { const s = secs.find((s) => r >= s.rva && r < s.rva + s.rawSize); return s ? r - s.rva + s.raw : null; };
const hex = (n) => "0x" + n.toString(16);
const rdata = secs.filter((s) => s.name === ".rdata");

function findAll(needle, lo = 0, hi = buf.length) {
  const out = []; let at = lo;
  while ((at = buf.indexOf(needle, at)) >= 0 && at < hi) { out.push(at); at++; }
  return out;
}

const out = {};
for (const name of names) {
  const mangled = `.?AV${name}@@`;
  const strOffs = findAll(Buffer.from(mangled + "\0", "latin1"));
  const entry = { mangled, type_descriptors: [] };
  for (const so of strOffs) {
    const tdRva = offToRva(so) - 0x10; // TypeDescriptor: pVFTable(8), spare(8), name[]
    const td = { td_rva: hex(tdRva), cols: [] };
    const needle = Buffer.alloc(4); needle.writeUInt32LE(tdRva);
    for (const r of rdata) {
      for (const hit of findAll(needle, r.raw, r.raw + r.rawSize)) {
        const colOff = hit - 0x0c; // COL: sig(4) offset(4) cdOffset(4) pTypeDescriptor(4) pClassDescriptor(4) pSelf(4)
        if (colOff < r.raw) continue;
        const colRva = offToRva(colOff);
        if (buf.readUInt32LE(colOff) !== 1 || buf.readUInt32LE(colOff + 0x14) !== colRva) continue;
        const vtNeedle = Buffer.alloc(8); vtNeedle.writeBigUInt64LE(imageBase + BigInt(colRva));
        const vtables = [];
        for (const r2 of rdata) for (const v of findAll(vtNeedle, r2.raw, r2.raw + r2.rawSize)) vtables.push(hex(offToRva(v) + 8));
        td.cols.push({ col_rva: hex(colRva), this_offset: hex(buf.readUInt32LE(colOff + 4)), vtables });
      }
    }
    entry.type_descriptors.push(td);
  }
  out[name] = entry;
  const vts = entry.type_descriptors.flatMap((t) => t.cols.map((c) => `${c.vtables.join("|") || "?"}(this+${c.this_offset})`));
  console.log(`${name.padEnd(26)} td=${entry.type_descriptors.map((t) => t.td_rva).join(",") || "NOT FOUND"} vtable=${vts.join(" ; ") || "-"}`);
}
if (process.env.OUT) fs.writeFileSync(process.env.OUT, JSON.stringify(out, null, 1));
