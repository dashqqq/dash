// Draws dash.ico from the "sit" cat in docs/LOOK.md. Run from this folder:
// node make-icon.mjs ../../../docs/LOOK.md dash.ico
import { readFileSync, writeFileSync } from 'node:fs';
import { deflateSync, crc32 } from 'node:zlib';
const [look, target, preview] = process.argv.slice(2);
const text = readFileSync(look, 'utf8').replaceAll('\r', '');
const colors = Object.fromEntries([...text.matchAll(/^\| `(\w)` \|.*?`#(\w{6})`/gm)].map(m => [m[1], m[2]]));
const cat = text.match(/### sit \(14 x 13\)[^`]*```\w*\n([^`]*)```/)[1].trimEnd().split('\n');
const BACK = 'f2c063';
const rgb = hex => [0, 2, 4].map(i => parseInt(hex.slice(i, i + 2), 16));
function png(size) {
  const zoom = Math.floor(size / 16), width = 14 * zoom, height = 13 * zoom;
  const left = (size - width) >> 1, top = (size - height) >> 1, radius = size * 0.2;
  const rows = [];
  for (let y = 0; y < size; y++) {
    const row = [0];
    for (let x = 0; x < size; x++) {
      const sign = (cat[Math.floor((y - top) / zoom)] ?? '')[Math.floor((x - left) / zoom)];
      let [r, g, b] = rgb(colors[sign] ?? BACK), cover = 0;
      for (let i = 0; i < 16; i++) {
        const px = x + (i % 4 + .5) / 4, py = y + ((i >> 2) + .5) / 4;
        const dx = Math.max(radius - px, px - size + radius, 0), dy = Math.max(radius - py, py - size + radius, 0);
        cover += Math.hypot(dx, dy) <= radius ? 1 : 0;
      }
      row.push(r, g, b, Math.round(cover * 255 / 16));
    }
    rows.push(...row);
  }
  const part = (name, data) => {
    const body = Buffer.concat([Buffer.from(name), data]), out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length); body.copy(out, 4); out.writeUInt32BE(crc32(body), body.length + 4);
    return out;
  };
  const head = Buffer.alloc(13); head.writeUInt32BE(size); head.writeUInt32BE(size, 4); head.set([8, 6, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from('\x89PNG\r\n\x1a\n', 'latin1'), part('IHDR', head), part('IDAT', deflateSync(Buffer.from(rows), { level: 9 })), part('IEND', Buffer.alloc(0))]);
}
const sizes = [16, 20, 24, 32, 40, 48, 64, 256], images = sizes.map(png);
const head = Buffer.alloc(6 + 16 * sizes.length); head.writeUInt16LE(1, 2); head.writeUInt16LE(sizes.length, 4);
let place = head.length;
sizes.forEach((size, i) => {
  const at = 6 + 16 * i; head.set([size % 256, size % 256, 0, 0, 1, 0, 32, 0], at);
  head.writeUInt32LE(images[i].length, at + 8); head.writeUInt32LE(place, at + 12); place += images[i].length;
});
writeFileSync(target, Buffer.concat([head, ...images]));
if (preview) writeFileSync(preview, png(256));
