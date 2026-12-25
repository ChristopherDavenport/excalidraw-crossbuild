// Golden data for the Rust ports of perfect-freehand 1.2.0 and
// @excalidraw/laser-pointer (crates/excalidraw-crossbuild-core/src/geometry/
// {perfect_freehand,laser_pointer}.rs).
//
// Runs the real packages from golden/upstream and writes ../cases.json.gz.
// Regenerate (needs golden/setup.sh to have installed upstream's deps):
//
//   crates/excalidraw-crossbuild-core/tests/data/freehand/gen/run.sh
//
// Numbers are written by JSON.stringify (shortest round-trip form); NaN and
// the infinities are written as the strings "NaN", "Infinity", "-Infinity".

import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";

import {
  getStroke,
  getStrokePoints,
} from "../../../../../../golden/upstream/node_modules/.pnpm/perfect-freehand@1.2.0/node_modules/perfect-freehand/dist/esm/index.js";
import { LaserPointer } from "../../../../../../golden/upstream/packages/laser-pointer/src";

// mulberry32, so inputs are reproducible
const rng = (seed: number) => {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
};

const EASINGS: Record<string, (t: number) => number> = {
  linear: (t) => t,
  easeOutSine: (t) => Math.sin((t * Math.PI) / 2),
  easeInQuad: (t) => t * t,
  easeOutCubic: (t) => --t * t * t + 1,
};

const enc = (v: any): any =>
  typeof v === "number"
    ? Number.isFinite(v)
      ? v
      : String(v)
    : Array.isArray(v)
    ? v.map(enc)
    : v && typeof v === "object"
    ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, enc(x)]))
    : v;

const walk = (r: () => number, n: number, withPressure: boolean, step: number) => {
  const pts: number[][] = [];
  let x = r() * 100;
  let y = r() * 100;
  let angle = r() * Math.PI * 2;
  for (let i = 0; i < n; i++) {
    angle += (r() - 0.5) * 1.2;
    const d = r() < 0.1 ? 0 : r() * step;
    x += Math.cos(angle) * d;
    y += Math.sin(angle) * d;
    const p = [Math.round(x * 1000) / 1000, Math.round(y * 1000) / 1000];
    if (withPressure) {
      p.push(Math.round(r() * 1000) / 1000);
    }
    pts.push(p);
  }
  return pts;
};

const freehand: any[] = [];
const laser: any[] = [];
const r = rng(42);
const lengths = [0, 1, 2, 3, 4, 5, 8, 13, 30, 80];
let k = 0;
for (const n of lengths) {
  for (let v = 0; v < 12; v++, k++) {
    const withPressure = v % 3 === 0;
    const points = walk(r, n, withPressure, v % 4 === 0 ? 2 : 15);
    const easing = Object.keys(EASINGS)[v % 4];
    const taper = (i: number) =>
      i % 5 === 0 ? undefined : i % 5 === 1 ? true : i % 5 === 2 ? 0 : Math.round(r() * 100);
    const options: any = {
      size: [16, 8.5, 2 * 4.25, 4 * 4.25, 1][v % 5],
      thinning: [0.5, 0.6, 0, -0.4, 1][(v + 1) % 5],
      smoothing: [0.5, 0, 0.9][v % 3],
      streamline: [0.5, 0, 0.3, 0.9][(v + k) % 4],
      simulatePressure: v % 2 === 0,
      last: v % 3 !== 1,
      easing,
      start: { cap: v % 7 !== 3, taper: taper(v), easing: Object.keys(EASINGS)[(v + 1) % 4] },
      end: { cap: v % 6 !== 2, taper: taper(v + 2), easing: Object.keys(EASINGS)[(v + 2) % 4] },
    };
    // the subset Excalidraw passes (no tapers, both caps)
    const plain = v % 4 === 1;
    if (plain) {
      delete options.start;
      delete options.end;
    }
    const jsOptions = {
      ...options,
      easing: EASINGS[options.easing],
      ...(options.start
        ? {
            start: { ...options.start, easing: EASINGS[options.start.easing] },
            end: { ...options.end, easing: EASINGS[options.end.easing] },
          }
        : {}),
    };
    freehand.push({
      points,
      options,
      strokePoints: getStrokePoints(points, jsOptions).map((p: any) => [
        p.point[0],
        p.point[1],
        p.pressure,
        p.distance,
        p.runningLength,
      ]),
      stroke: getStroke(points, jsOptions),
    });

    const size = [2.8, 1.4, 5.6, 0.5][v % 4];
    const streamline = [0.5, 0, 0.3, 0.9][v % 4];
    const lp = new LaserPointer({
      size,
      streamline,
      simplify: 0,
      sizeMapping: ({ pressure }: any) => Math.max(0.1, pressure),
    });
    for (const p of points) {
      lp.addPoint([p[0], p[1], p[2] ?? 1]);
    }
    laser.push({ points, size, streamline, outline: n ? lp.getStrokeOutline() : [] });
  }
}

const out = process.argv[2];
fs.writeFileSync(
  path.join(out, "cases.json.gz"),
  zlib.gzipSync(JSON.stringify(enc({ freehand, laser }))),
);
console.log(`${freehand.length} freehand cases, ${laser.length} laser cases`);
