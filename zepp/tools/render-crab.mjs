// Genera los fotogramas PNG del cangrejo (contracts.md §10.2). Node sin dependencias.
// Uso: node zepp/tools/render-crab.mjs   ->  zepp/assets/common.r/crab/<mood>_<n>.png
// Arte y movimientos adaptados de crab-buddy (MIT, (c) 2026 pvjbuilds), vía docs/mockups/watch-remote.html.
import { deflateSync } from 'node:zlib';
import { mkdirSync, writeFileSync, readdirSync, unlinkSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const SCALE = 8;
const VX = -6, VY = -2, GW = 38, GH = 30; // viewBox -6 -2 38 30
const W = GW * SCALE, H = GH * SCALE; // 304x240

const O = '#D97757', I = '#1F1E1D', G = '#8E929A', B = '#7A4A26', GR = '#1D9E75', BL = '#378ADD', BLUE = '#6B8AFD';
const LENS = '#65808F'; // rgba(169,214,245,.6) sobre negro
const ZC = '#9A9890';

/** Cuenta de fotogramas y fps (6-12 fotogramas por estado). El fps se exporta en frames.json para la página. */
export const MOODS = {
  doze: { n: 12, fps: 3 },
  night: { n: 12, fps: 2 },
  think: { n: 12, fps: 6 },
  read: { n: 8, fps: 7 },
  type: { n: 8, fps: 10 },
  test: { n: 8, fps: 8 },
  git: { n: 6, fps: 12 },
  web: { n: 8, fps: 8 },
  sub: { n: 8, fps: 8 },
  mcp: { n: 8, fps: 8 },
  run: { n: 8, fps: 12 },
  ask: { n: 8, fps: 8 },
  done: { n: 8, fps: 10 },
};

// ---- primitivas ----
const R = (x, y, w, h, c, a = 1) => ({ x, y, w, h, c, a });
const move = (ops, dx, dy) => ops.map((o) => ({ ...o, x: o.x + dx, y: o.y + dy }));
const shift = (ops, dx, dy) => (dx || dy ? move(ops, dx, dy) : ops);
const alpha = (ops, a) => ops.map((o) => ({ ...o, a: o.a * a }));
/** Inclinación al estilo rotate(): cada fila de 1 unidad se desplaza según su altura. s en [0,1]. */
function sway(ops, s) {
  const out = [];
  for (const o of ops) {
    const y0 = Math.round(o.y), y1 = Math.round(o.y + o.h);
    for (let y = y0; y < y1; y++) {
      out.push({ ...o, y, h: 1, x: o.x + Math.round(-s * 0.09 * (26 - (y + 0.5))) });
    }
  }
  return out;
}
const sin2 = (t) => Math.pow(Math.sin(Math.PI * t), 2); // 0 -> 1 -> 0 con t en [0,1]
const hex = (c) => [parseInt(c.slice(1, 3), 16), parseInt(c.slice(3, 5), 16), parseInt(c.slice(5, 7), 16)];

// ---- piezas ----
const eyesOpen = () => [R(9, 12, 2, 2, I), R(19, 12, 2, 2, I)];
const eyesShut = () => [R(9, 14, 2, 1, I), R(19, 14, 2, 1, I)];
const body = () => [R(7, 10, 16, 12, O), R(3, 14, 4, 4, O)];
const arm = (y) => [R(23, y, 4, 4, O)];
const legsA = () => [R(7, 22, 2, 4, O), R(17, 22, 2, 4, O)];
const legsB = () => [R(11, 22, 2, 4, O), R(21, 22, 2, 4, O)];
const laptop = (cursorOn) => [
  R(-6, 11, 8, 8, '#2C2C2A'),
  ...(cursorOn ? [R(-4, 13, 3, 1, BLUE)] : []),
  R(-6, 19, 10, 1, '#B4B2A9'), R(-6, 20, 10, 1, B), R(-5, 21, 1, 5, B), R(2, 21, 1, 5, B),
];
const lupa = () => [
  R(25, 6, 4, 1, G), R(24, 7, 1, 3, G), R(29, 7, 1, 3, G), R(25, 10, 4, 1, G), R(25, 7, 4, 3, LENS), R(24, 11, 2, 3, B),
];
const check = (a = 1) => [R(12, 3, 2, 2, GR, a), R(14, 5, 2, 2, GR, a), R(16, 3, 2, 2, GR, a), R(18, 1, 2, 2, GR, a)];
const question = (a = 1) => [
  R(13, 1, 4, 1, BL, a), R(17, 2, 1, 2, BL, a), R(15, 4, 2, 1, BL, a), R(15, 5, 1, 2, BL, a), R(15, 8, 1, 1, BL, a),
];
const confetti = (f) => {
  const p = [[6, 2, 2, 2, GR], [12, 0, 2, 2, '#F5C542'], [19, 2, 2, 2, BL], [24, 1, 2, 2, '#D4537E']];
  return p.filter((_, i) => (f + i * 2) % 4 < 3).map(([x, y, w, h, c]) => R(x, y, w, h, c));
};
const zeta = (t) => {
  // «z» de 3x4 que sube y se desvanece (translate 4,-7).
  const x = 24 + Math.round(4 * t), y = 8 - Math.round(7 * t);
  const a = t < 0.3 ? t / 0.3 : 1 - (t - 0.3) / 0.7;
  return alpha([R(x, y, 3, 1, ZC), R(x + 1, y + 1, 1, 1, ZC), R(x, y + 2, 1, 1, ZC), R(x, y + 3, 3, 1, ZC)], Math.max(0, a));
};
const gust = (f) => [R(24, 2 + (f % 2), 1, 1, '#9A9890')];

/** Compone un fotograma: lista de rects en unidades de rejilla (orden de pintado). */
function scene(mood, f) {
  const n = MOODS[mood].n;
  const t = f / n; // fase 0..1 del bucle
  let dyBody = 0, dxEyes = 0, armY = 14, armDy = 0, props = [], beside = [], legs = [0, 0], eyes = eyesOpen();
  let extra = [], jump = 0, swayS = 0;
  switch (mood) {
    case 'doze':
      eyes = eyesShut();
      dyBody = [0, 0, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0][f]; // cb-bob 4 s
      extra = zeta(t);
      break;
    case 'night':
      eyes = eyesShut();
      dyBody = [0, 0, 0, 1, 1, 1, 1, 1, 1, 0, 0, 0][f];
      beside = [
        R(0, 0, 3, 1, '#F5C542'), R(-1, 1, 2, 1, '#F5C542'), R(-1, 2, 2, 2, '#F5C542'), R(0, 4, 3, 1, '#F5C542'),
        R(1, 1, 1, 1, '#000000'), R(1, 2, 2, 2, '#000000'),
      ];
      props = [...(f % 4 < 3 ? [R(12, 2, 1, 1, '#DDE')] : []), ...(f % 6 < 4 ? [R(20, 5, 1, 1, '#DDE')] : [])];
      extra = zeta(t);
      break;
    case 'think':
      dxEyes = [0, -1, -1, 0, 0, 1, 1, 1, 0, 0, 0, 0][f]; // cb-look
      swayS = sin2(t);
      break;
    case 'read': {
      const s = sin2(t);
      dxEyes = Math.round(s);
      armY = 10;
      props = move(lupa(), -Math.round(2 * s), Math.round(s));
      break;
    }
    case 'type':
      dxEyes = -1;
      armDy = f % 2 ? -1 : 0;
      beside = laptop(f < 4);
      legs = [[0, 0, -1, -1][f % 4], [-1, -1, 0, 0][f % 4]];
      break;
    case 'test':
      armDy = -Math.round(3 * sin2(t));
      props = check(f % 4 < 2 ? 1 : 0.15);
      legs = [[0, 0, -1, -1][f % 4], [-1, -1, 0, 0][f % 4]];
      break;
    case 'git': {
      const s = sin2(t);
      const col = Math.round(4 - s * 0.6); // scaleX(.85)
      const fl = [];
      for (let c = 0; c < col; c++) fl.push(R(27 + c, 2 + Math.round(-0.25 * c * s * 1.4), 1, 3, GR));
      props = [R(26, 2, 1, 12, G), ...fl];
      break;
    }
    case 'web':
      // Globo con meridianos (sin arte en la maqueta), los ojos siguen su giro.
      dxEyes = [0, 0, 1, 1, 0, 0, -1, -1][f];
      armY = 10;
      props = [
        R(25, 2, 4, 1, BL), R(24, 3, 1, 4, BL), R(29, 3, 1, 4, BL), R(25, 7, 4, 1, BL),
        R(25 + [0, 1, 2, 3, 3, 2, 1, 0][f] % 4, 3, 1, 4, '#A9D6F5'), R(25, 5, 4, 1, '#A9D6F5'),
      ];
      break;
    case 'sub': {
      // Un cangrejito ayudante salta a su lado; el grande le mira.
      const hop = [0, -1, -2, -2, -1, 0, 0, 0][f];
      dxEyes = -1;
      armDy = [0, 0, -1, -1, -1, 0, 0, 0][f];
      beside = [
        R(-5, 19 + hop, 5, 4, O), R(-4, 20 + hop, 1, 1, I), R(-2, 20 + hop, 1, 1, I),
        R(-5, 23, 1, 2, O), R(-1, 23, 1, 2, O),
      ];
      break;
    }
    case 'mcp': {
      // Enchufe y chispa (sin arte en la maqueta).
      armY = 10;
      const P = '#7F77DD';
      props = [R(25, 1, 1, 2, P), R(28, 1, 1, 2, P), R(24, 3, 6, 3, P), R(26, 6, 2, 2, P), R(26, 8, 2, 1, G)];
      if (f % 4 < 2) props.push(R(30, 4, 1, 1, '#F5C542'), R(31, 2, 1, 1, '#F5C542'), R(30, 0, 1, 1, '#F5C542'));
      dxEyes = f % 8 < 4 ? 1 : 0;
      break;
    }
    case 'run': {
      dyBody = f % 2;
      dxEyes = 1;
      legs = [[0, -1, 0, -1][f % 4], [-1, 0, -1, 0][f % 4]];
      props = [R(24, 1, 1, 1, G), R(25, 2, 1, 1, G), R(24, 3, 1, 1, G), ...(f % 4 < 2 ? [R(27, 3, 3, 1, G)] : [])];
      break;
    }
    case 'ask':
      armY = 10;
      armDy = -[0, 2, 3, 4, 4, 3, 2, 0][f];
      props = question([1, 0.8, 0.55, 0.3, 0.15, 0.3, 0.55, 0.8][f]);
      break;
    case 'done':
      jump = [0, -3, -5, -5, -4, -2, -1, 0][f];
      armY = 10;
      extra = confetti(f); // el confeti no salta con el cuerpo: así no se sale del lienzo
      break;
  }
  // los ojos se desplazan solos; brazo y prop acompañan al cuerpo
  const bodyOps = [...body(), ...shift(eyes, dxEyes, 0), ...shift(arm(armY), 0, armDy), ...props];
  let group = [
    ...beside,
    ...shift(bodyOps, 0, dyBody),
    ...shift(legsA(), 0, legs[0]),
    ...shift(legsB(), 0, legs[1]),
  ];
  if (swayS) group = sway(group, swayS);
  group = shift(group, 0, jump);
  return [...group, ...extra];
}

// ---- rasterizado ----
function rasterize(ops) {
  const px = new Uint8Array(W * H * 4); // transparente
  for (const o of ops) {
    const [r, g, b] = hex(o.c);
    const x0 = Math.max(0, Math.round(o.x - VX)), x1 = Math.min(GW, Math.round(o.x + o.w - VX));
    const y0 = Math.max(0, Math.round(o.y - VY)), y1 = Math.min(GH, Math.round(o.y + o.h - VY));
    for (let y = y0 * SCALE; y < y1 * SCALE; y++) {
      for (let x = x0 * SCALE; x < x1 * SCALE; x++) {
        const i = (y * W + x) * 4;
        if (o.a >= 1) {
          px[i] = r; px[i + 1] = g; px[i + 2] = b; px[i + 3] = 255;
        } else {
          const da = px[i + 3] / 255;
          const oa = o.a + da * (1 - o.a);
          px[i] = Math.round((r * o.a + px[i] * da * (1 - o.a)) / oa);
          px[i + 1] = Math.round((g * o.a + px[i + 1] * da * (1 - o.a)) / oa);
          px[i + 2] = Math.round((b * o.a + px[i + 2] * da * (1 - o.a)) / oa);
          px[i + 3] = Math.round(oa * 255);
        }
      }
    }
  }
  return px;
}

// ---- PNG ----
const CRC = new Uint32Array(256).map((_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
function crc32(buf) {
  let c = 0xffffffff;
  for (const b of buf) c = CRC[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}
function chunk(type, data) {
  const out = Buffer.alloc(12 + data.length);
  out.writeUInt32BE(data.length, 0);
  out.write(type, 4, 'ascii');
  data.copy(out, 8);
  out.writeUInt32BE(crc32(out.subarray(4, 8 + data.length)), 8 + data.length);
  return out;
}
export function encodePng(px, w, h) {
  const raw = Buffer.alloc((w * 4 + 1) * h);
  for (let y = 0; y < h; y++) {
    raw[y * (w * 4 + 1)] = 0; // filtro None
    Buffer.from(px.buffer, px.byteOffset + y * w * 4, w * 4).copy(raw, y * (w * 4 + 1) + 1);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8; ihdr[9] = 6; // 8 bits, RGBA
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk('IHDR', ihdr), chunk('IDAT', deflateSync(raw, { level: 9 })), chunk('IEND', Buffer.alloc(0)),
  ]);
}

// ---- main ----
const here = dirname(fileURLToPath(import.meta.url));
if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const dir = join(here, '..', 'assets', 'common.r', 'crab');
  mkdirSync(dir, { recursive: true });
  for (const f of readdirSync(dir)) if (f.endsWith('.png')) unlinkSync(join(dir, f));
  let total = 0;
  for (const [mood, { n }] of Object.entries(MOODS)) {
    for (let f = 0; f < n; f++) {
      const png = encodePng(rasterize(scene(mood, f)), W, H);
      total += png.length;
      writeFileSync(join(dir, `${mood}_${f}.png`), png);
    }
  }
  console.log(`${Object.keys(MOODS).length} estados, ${total} bytes`);
}
