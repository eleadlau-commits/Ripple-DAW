// Makes the Windows icon (app/web/brand/ripple-workspace.ico) from the brand mark
// (app/web/brand/ripple-workspace-mark-light.svg): the light mark on a dark rounded tile, so it
// reads on light and dark taskbars alike, at 16, 24, 32, 48, 64, 128 and 256 px. The .ico is
// committed; run this again only when the mark changes:
//
//   npm install --prefix /tmp/resvg @resvg/resvg-js@2   (resvg, MPL-2.0: a tool here, not shipped)
//   node scripts/make-icon.mjs [/tmp/resvg]
//
// Each size is a PNG inside the .ico (Windows Vista and later read them). ripple-desktop's and
// ripple-ui's build.rs embed the .ico as the exe's icon; the windows take it from there.

import { readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const brand = join(root, 'app/web/brand');
const resvgAt = process.argv[2] || '/tmp/resvg';
const { Resvg } = createRequire(join(resvgAt, 'node_modules/'))('@resvg/resvg-js');

export const SIZES = [16, 24, 32, 48, 64, 128, 256];

// The mark's own drawing (its viewBox and contents), placed inside the tile.
const mark = readFileSync(join(brand, 'ripple-workspace-mark-light.svg'), 'utf8');
const viewBox = mark.match(/viewBox="([^"]+)"/)[1];
const inner = mark.replace(/^[\s\S]*?<svg[^>]*>/, '').replace(/<\/svg>\s*$/, '');

// The tile fills more of a small icon (its corners and margin would eat the bars).
function svgFor(size) {
  const small = size <= 24;
  const pad = small ? 0 : 12; // of 256
  const r = small ? 40 : 52;
  const art = small ? 14 : 34; // the mark's margin inside the tile
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 256 256">
  <defs><linearGradient id="tile" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="#343b47"/><stop offset="1" stop-color="#1c2129"/>
  </linearGradient></defs>
  <rect x="${pad}" y="${pad}" width="${256 - 2 * pad}" height="${256 - 2 * pad}" rx="${r}" fill="url(#tile)"/>
  <svg x="${pad + art}" y="${pad + art}" width="${256 - 2 * (pad + art)}" height="${256 - 2 * (pad + art)}" viewBox="${viewBox}">${inner}</svg>
</svg>`;
}

function png(size) {
  return new Resvg(svgFor(size), { fitTo: { mode: 'width', value: size } }).render().asPng();
}

// ICONDIR, one ICONDIRENTRY per image, then the images (PNG).
export function ico(images) {
  const head = Buffer.alloc(6 + 16 * images.length);
  head.writeUInt16LE(0, 0);
  head.writeUInt16LE(1, 2); // an icon
  head.writeUInt16LE(images.length, 4);
  let at = head.length;
  images.forEach(({ size, data }, i) => {
    const e = 6 + 16 * i;
    head.writeUInt8(size >= 256 ? 0 : size, e); // 0 means 256
    head.writeUInt8(size >= 256 ? 0 : size, e + 1);
    head.writeUInt8(0, e + 2); // no palette
    head.writeUInt8(0, e + 3);
    head.writeUInt16LE(1, e + 4); // planes
    head.writeUInt16LE(32, e + 6); // bits per pixel
    head.writeUInt32LE(data.length, e + 8);
    head.writeUInt32LE(at, e + 12);
    at += data.length;
  });
  return Buffer.concat([head, ...images.map((im) => im.data)]);
}

const images = SIZES.map((size) => ({ size, data: png(size) }));
writeFileSync(join(brand, 'ripple-workspace.ico'), ico(images));
console.log(`app/web/brand/ripple-workspace.ico: ${SIZES.join(', ')} px`);
