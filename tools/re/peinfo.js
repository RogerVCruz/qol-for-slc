// Read-only PE header + section summary and SHA-256 of a file.
const fs = require("fs"), crypto = require("crypto");
const p = process.argv[2];
const b = fs.readFileSync(p);
const sha = crypto.createHash("sha256").update(b).digest("hex");
const pe = b.readUInt32LE(0x3c);
const coff = pe + 4;
const nsec = b.readUInt16LE(coff + 2), ts = b.readUInt32LE(coff + 4), optsz = b.readUInt16LE(coff + 16);
const opt = coff + 20;
const magic = b.readUInt16LE(opt);
const entry = b.readUInt32LE(opt + 16);
const imageBase = b.readBigUInt64LE(opt + 24);
const sizeOfImage = b.readUInt32LE(opt + 56);
console.log(JSON.stringify({ path: p, size: b.length, sha256: sha, pe_magic: "0x" + magic.toString(16), timestamp_utc: new Date(ts * 1000).toISOString(), image_base: "0x" + imageBase.toString(16), entry_rva: "0x" + entry.toString(16), size_of_image: "0x" + sizeOfImage.toString(16) }));
let s = opt + optsz;
for (let i = 0; i < nsec; i++, s += 40) {
  const name = b.toString("latin1", s, s + 8).replace(/\0+$/, "");
  const vsz = b.readUInt32LE(s + 8), va = b.readUInt32LE(s + 12), rsz = b.readUInt32LE(s + 16), raw = b.readUInt32LE(s + 20), ch = b.readUInt32LE(s + 36);
  console.log(`${name.padEnd(8)} va=0x${va.toString(16).padStart(8,"0")} vsz=0x${vsz.toString(16).padStart(8,"0")} raw=0x${raw.toString(16).padStart(8,"0")} rsz=0x${rsz.toString(16).padStart(8,"0")} ch=0x${ch.toString(16)}`);
}
