// Golden data for the Rust port of @excalidraw/sloppy (crates/excalidraw-crossbuild-core/src/rough).
//
// Runs upstream's real TypeScript (golden/upstream/packages/{sloppy,element})
// and writes the generated op sets to ../generator.json.gz and ../elements.json.
//
// Regenerate (needs golden/setup.sh to have installed upstream's deps):
//
//   crates/excalidraw-crossbuild-core/tests/data/rough/gen/run.sh
//
// which bundles this file with upstream's esbuild (resolving workspace
// packages to their sources) and runs it with node.
//
// Numbers are written by JSON.stringify (shortest round-trip form, so the
// Rust side parses the exact same doubles); -0, NaN and the infinities,
// which JSON cannot hold, are written as the strings "-0", "NaN",
// "Infinity", "-Infinity".

import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";

import { Random } from "../../../../../../golden/upstream/packages/math/src/random";
import { pointFrom, pointRotateRads } from "../../../../../../golden/upstream/packages/math/src/point";
import { RoughGenerator } from "../../../../../../golden/upstream/packages/sloppy/src/generator";
import { pointsOnPath } from "../../../../../../golden/upstream/packages/sloppy/src/pointsOnPath";
import { generateRoughOptions } from "../../../../../../golden/upstream/packages/element/src/shape";
import {
  getDiamondPoints,
  getMinMaxXYFromCurvePathOps,
} from "../../../../../../golden/upstream/packages/element/src/bounds";
import { getCurvePathOps } from "../../../../../../golden/upstream/packages/element/src/geometricShapes";

type Pt = [number, number];

const OUT_DIR = path.resolve(process.argv[2] ?? ".");

// -- Math.random: a fixed sequence, restarted per case -----------------------

const MATH_RANDOM_SEED = 99;
let mathRandom = new Random(MATH_RANDOM_SEED);
Math.random = () => mathRandom.next();
const resetMathRandom = () => {
  mathRandom = new Random(MATH_RANDOM_SEED);
};

// -- number encoding ---------------------------------------------------------

const num = (v: number): number | string => {
  if (Object.is(v, -0)) {
    return "-0";
  }
  if (!Number.isFinite(v)) {
    return String(v);
  }
  return v;
};

const encodeSets = (sets: any[]) =>
  sets.map((s) => ({
    type: s.type,
    ops: s.ops.map((o: any) => [o.op, ...o.data.map(num)]),
  }));

// -- inputs ------------------------------------------------------------------

const rnd = new Random(42);
const between = (min: number, max: number) => min + rnd.next() * (max - min);
const points = (count: number, size: number): Pt[] =>
  Array.from({ length: count }, () => [between(-size, size), between(-size, size)]);
const pick = <T>(list: readonly T[]): T => list[Math.floor(rnd.next() * list.length)];

const PATH_POINTS = points(6, 150);
const POLYGON_POINTS = points(7, 150);
const CURVE_POINTS_2 = points(2, 100);
const CURVE_POINTS_3 = points(3, 100);
const CURVE_POINTS_12 = points(12, 200);
const LOOP_POINTS: Pt[] = [[0, 0], [80, -20], [120, 60], [30, 90], [2, 3]];

type Call = { method: string; args: any[] };

type Shape = { name: string; fillable: boolean; call: Call; big?: boolean };

const SHAPES: Shape[] = [
  { name: "line", fillable: false, call: { method: "line", args: [0, 0, 120, 40] } },
  { name: "mid line", fillable: false, call: { method: "line", args: [0, 0, 240, 180] } },
  { name: "long line", fillable: false, call: { method: "line", args: [-300, 10, 400, 380] } },
  { name: "zero line", fillable: false, call: { method: "line", args: [5, 5, 5, 5] } },
  { name: "rectangle", fillable: true, call: { method: "rectangle", args: [10, 20, 200, 120] } },
  {
    name: "rectangle on a scan-line boundary",
    fillable: true,
    call: { method: "rectangle", args: [0, 0, 10, 33.7075484089997] },
  },
  { name: "negative rectangle", fillable: true, call: { method: "rectangle", args: [10, 20, -80, -60] } },
  { name: "tiny rectangle", fillable: true, call: { method: "rectangle", args: [0, 0, 6, 3] } },
  { name: "ellipse", fillable: true, call: { method: "ellipse", args: [100, 60, 200, 120] } },
  { name: "large ellipse", fillable: true, big: true, call: { method: "ellipse", args: [0, 0, 900, 300] } },
  { name: "tiny ellipse", fillable: true, call: { method: "ellipse", args: [3, 2, 6, 4] } },
  { name: "circle", fillable: true, call: { method: "circle", args: [50, 50, 80] } },
  { name: "linearPath", fillable: false, call: { method: "linearPath", args: [PATH_POINTS] } },
  { name: "linearPath (2 points)", fillable: false, call: { method: "linearPath", args: [CURVE_POINTS_2] } },
  { name: "linearPath (1 point)", fillable: false, call: { method: "linearPath", args: [[[1, 2]]] } },
  { name: "polygon", fillable: true, call: { method: "polygon", args: [POLYGON_POINTS] } },
  { name: "polygon (loop)", fillable: true, call: { method: "polygon", args: [LOOP_POINTS] } },
  { name: "curve (2 points)", fillable: false, call: { method: "curve", args: [CURVE_POINTS_2] } },
  { name: "curve (3 points)", fillable: true, call: { method: "curve", args: [CURVE_POINTS_3] } },
  { name: "curve (12 points)", fillable: true, big: true, call: { method: "curve", args: [CURVE_POINTS_12] } },
  { name: "curve (loop)", fillable: true, call: { method: "curve", args: [LOOP_POINTS] } },
  { name: "open arc", fillable: false, call: { method: "arc", args: [100, 100, 200, 160, 0.3, 2.1, false] } },
  {
    name: "closed arc",
    fillable: true,
    big: true,
    call: { method: "arc", args: [100, 100, 200, 160, -1, Math.PI * 1.4, true] },
  },
  { name: "full arc", fillable: true, big: true, call: { method: "arc", args: [0, 0, 300, 300, 0, Math.PI * 3, true] } },
  { name: "reversed arc", fillable: true, big: true, call: { method: "arc", args: [0, 0, 300, 300, 2, 1, true] } },
  {
    name: "path (rounded rectangle)",
    fillable: true,
    call: {
      method: "path",
      args: [
        "M 32 0 L 168 0 Q 200 0 200 32 L 200 88 Q 200 120 168 120 L 32 120 Q 0 120 0 88 L 0 32 Q 0 0 32 0",
      ],
    },
  },
  {
    name: "path (relative commands)",
    fillable: true,
    call: {
      method: "path",
      args: ["m10 10 h80 v40 c10 10 20 10 30 0 s20 -10 30 0 q10 20 20 0 t20 0 l-40 60 z"],
    },
  },
  {
    name: "path (arcs)",
    fillable: true,
    call: {
      method: "path",
      args: ["M0 0 L100 0 A100 80 0 0 1 0 80 Z M150 0 a50 50 0 1 0 100 0 a50 50 0 1 0 -100 0"],
    },
  },
  {
    name: "path (rotated arcs)",
    fillable: true,
    big: true,
    call: { method: "path", args: ["M10 10 A60 30 30 1 1 90 70 A10 10 0 0 0 10 10 M0 0 A5 5 0 0 1 300 0"] },
  },
  {
    name: "path (subpaths, packed numbers)",
    fillable: true,
    call: { method: "path", args: ["M0,0L-.5.5,10e1,20H150V-20ZM200 200C210,180-5e-1 160 230 200z"] },
  },
  {
    name: "path (elbow arrow)",
    fillable: false,
    call: { method: "path", args: ["M 0 0 L 84 0 Q 100 0 100 16 L 100 84 Q 100 100 116 100 L 200 100"] },
  },
  {
    name: "path (whitespace clean-up, implicit move)",
    fillable: true,
    call: { method: "path", args: ["L 10 - 5\nL40 40 T 60 0 S 80 10 90 0"] },
  },
  { name: "path (moves only)", fillable: true, call: { method: "path", args: ["M0 0 M10 10 m5 5"] } },
];

// -- options -----------------------------------------------------------------

const SEEDS = [1, 12345, 987654321, 1804289383, 2147483646, 2147483647, 0];
const ROUGHNESS = [0, 1, 2, 0.5, 1 / 3, 2 / 3, 2.5];
const STROKE_WIDTHS = [1, 2, 4, 0.5];
const FILL_STYLES = ["hachure", "cross-hatch", "zigzag", "solid", "dots", "dashed", "zigzag-line"];

/** options the way `generateRoughOptions` builds them */
const excalidrawOptions = (shape: Shape, fillStyle: string | null) => {
  const strokeWidth = pick(STROKE_WIDTHS);
  const solid = rnd.next() < 0.6;
  const o: any = {
    seed: pick(SEEDS),
    disableMultiStroke: !solid,
    strokeWidth: solid ? strokeWidth : strokeWidth + 0.5,
    fillWeight: strokeWidth / 2,
    hachureGap: strokeWidth * 4,
    roughness: pick(ROUGHNESS),
    stroke: "#1e1e1e",
    preserveVertices: rnd.next() < 0.5,
  };
  if (fillStyle) {
    o.fillStyle = fillStyle;
    o.fill = "#a5d8ff";
  }
  if (shape.call.method === "ellipse" && rnd.next() < 0.7) {
    o.curveFitting = 1;
  }
  return o;
};

/** plain roughjs options, defaults left in place */
const roughOptions = (fillStyle: string | null) => {
  const o: any = { seed: pick(SEEDS), roughness: pick(ROUGHNESS) };
  if (rnd.next() < 0.3) {
    o.bowing = pick([0, 2, 5]);
  }
  if (rnd.next() < 0.3) {
    o.maxRandomnessOffset = pick([0, 1, 4]);
  }
  if (rnd.next() < 0.3) {
    o.curveStepCount = pick([4, 15]);
  }
  if (rnd.next() < 0.2) {
    o.curveTightness = pick([0.5, -0.3]);
  }
  if (rnd.next() < 0.3) {
    o.hachureAngle = pick([0, 30, -90, 60]);
  }
  if (rnd.next() < 0.2) {
    o.disableMultiStrokeFill = true;
  }
  if (fillStyle) {
    o.fillStyle = fillStyle;
    o.fill = "red";
    if (rnd.next() < 0.4) {
      o.dashOffset = pick([3, 10]);
      o.dashGap = pick([2, 6]);
    }
    if (rnd.next() < 0.4) {
      o.zigzagOffset = pick([2, 7]);
    }
    if (rnd.next() < 0.4) {
      o.fillWeight = pick([1, 3]);
    }
    if (rnd.next() < 0.4) {
      o.hachureGap = pick([3, 9]);
    }
  }
  if (rnd.next() < 0.15) {
    o.stroke = "none";
  }
  if (rnd.next() < 0.15) {
    o.simplification = pick([0.5, 0.9, 2]);
  }
  if (rnd.next() < 0.15) {
    o.fillShapeRoughnessGain = 0.3;
  }
  return o;
};

/**
 * keeps the fills (dots: one ellipse per dot) from filling the file: wider
 * gaps for the fill styles Excalidraw does not use, and on big shapes
 */
const limitFill = (shape: Shape, o: any) => {
  const minGap =
    (o.fillStyle === "dots" ? 40 : ["dashed", "zigzag-line"].includes(o.fillStyle) ? 16 : 0) *
    (shape.big ? 3 : 1);
  const gap = o.hachureGap ?? -1;
  const effective = gap < 0 ? (o.strokeWidth ?? 1) * 4 : gap;
  if (o.fill && effective < Math.max(minGap, shape.big ? 10 : 0)) {
    o.hachureGap = Math.max(minGap, shape.big ? 10 : 0);
  }
  return o;
};

// -- generator cases ---------------------------------------------------------

type Case = {
  name: string;
  generatorOptions: any | null;
  calls: { method: string; args: any[]; options: any | null }[];
  results?: any[];
};

const cases: Case[] = [];

for (const shape of SHAPES) {
  const add = (label: string, options: any | null, generatorOptions: any = null) =>
    cases.push({
      name: `${shape.name} / ${label}`,
      generatorOptions,
      calls: [{ ...shape.call, options: options && limitFill(shape, options) }],
    });

  if (shape.fillable) {
    for (const fillStyle of FILL_STYLES) {
      add(`excalidraw ${fillStyle}`, excalidrawOptions(shape, fillStyle));
      add(`roughjs ${fillStyle}`, roughOptions(fillStyle));
    }
  }
  for (let i = 0; i < 5; i++) {
    add(`excalidraw #${i}`, excalidrawOptions(shape, null));
  }
  for (let i = 0; i < 3; i++) {
    add(`roughjs #${i}`, roughOptions(null));
  }
  // every roughness / disableMultiStroke / preserveVertices combination
  for (const roughness of [0, 1 / 3, 0.5, 1, 2]) {
    for (const solid of [true, false]) {
      add(`grid r=${roughness} solid=${solid}`, {
        seed: 1804289383,
        roughness,
        disableMultiStroke: !solid,
        preserveVertices: roughness < 2,
        strokeWidth: solid ? 2 : 2.5,
        fillWeight: 1,
        hachureGap: 8,
      });
    }
  }
  add("no options", null);
  // randomizer created on, and kept by, the generator's default options
  cases.push({
    name: `${shape.name} / default options twice`,
    generatorOptions: { seed: 77 },
    calls: [
      { ...shape.call, options: null },
      { ...shape.call, options: null },
      { ...shape.call, options: { roughness: 2 } },
    ],
  });
}

// a single-point subpath, pattern-filled and simplified: the one input the
// Rust port knowingly gets wrong (see RoughGenerator::path)
cases.push({
  name: "path (single-point subpath, simplified)",
  generatorOptions: null,
  calls: [
    {
      method: "path",
      args: ["M0 0 M10 10 m5 5"],
      options: { seed: 2147483646, roughness: 0, fillStyle: "zigzag", fill: "red", simplification: 0.5 },
    },
  ],
});

const isKnownDifference = (call: { method: string; args: any[]; options: any }) => {
  const o = call.options;
  return (
    call.method === "path" &&
    !!o &&
    o.simplification > 0 &&
    o.simplification < 1 &&
    !!o.fill &&
    o.fillStyle !== "solid" &&
    o.stroke !== "none" &&
    pointsOnPath(call.args[0]).some((set) => set.length === 1)
  );
};

for (const c of cases) {
  resetMathRandom();
  const generator = new RoughGenerator(c.generatorOptions ? { options: c.generatorOptions } : undefined);
  if (c.calls.some(isKnownDifference)) {
    (c as any).knownDifference = true;
  }
  c.results = c.calls.map((call) => {
    const args = call.args.map((a) =>
      Array.isArray(a) ? a.map((p: Pt) => [p[0], p[1]]) : a,
    );
    if (call.method === "arc") {
      // arc(x, y, w, h, start, stop, closed, options)
      const d = (generator as any).arc(...args, call.options ?? undefined);
      return { shape: d.shape, sets: encodeSets(d.sets) };
    }
    const d = (generator as any)[call.method](...args, call.options ?? undefined);
    return { shape: d.shape, sets: encodeSets(d.sets) };
  });
}

// -- element cases -----------------------------------------------------------

const baseElement = (type: string, extra: any) => ({
  id: `el-${type}`,
  type,
  x: 10,
  y: 20,
  width: 100,
  height: 50,
  angle: 0,
  strokeColor: "#1e1e1e",
  backgroundColor: "transparent",
  fillStyle: "solid",
  strokeWidth: 2,
  strokeStyle: "solid",
  roughness: 1,
  opacity: 100,
  groupIds: [],
  frameId: null,
  index: "a0",
  roundness: null,
  seed: 1,
  version: 1,
  versionNonce: 1,
  isDeleted: false,
  boundElements: null,
  updated: 1,
  link: null,
  locked: false,
  ...extra,
});

const linear = (type: string, pts: Pt[], extra: any) => {
  const xs = pts.map((p) => p[0]);
  const ys = pts.map((p) => p[1]);
  return baseElement(type, {
    width: Math.max(...xs) - Math.min(...xs),
    height: Math.max(...ys) - Math.min(...ys),
    points: pts,
    startBinding: null,
    endBinding: null,
    startArrowhead: null,
    endArrowhead: type === "arrow" ? "arrow" : null,
    ...(type === "arrow" ? { elbowed: false } : { polygon: false }),
    ...extra,
  });
};

const ELEMENT_SEEDS = [1, 1278240551, 2017030221, 449491170, 2147483647];
const COLORS = ["transparent", "#ffc9c9", "#ffc9c900", "rgba(0,0,0,0)"];

const elements: any[] = [];
const variants = (make: (v: any) => any) => {
  for (const roughness of [0, 1, 2]) {
    for (const strokeStyle of ["solid", "dashed", "dotted"]) {
      elements.push(
        make({
          roughness,
          strokeStyle,
          seed: pick(ELEMENT_SEEDS),
          strokeWidth: pick([1, 2, 4]),
          backgroundColor: pick(COLORS),
          fillStyle: pick(["hachure", "cross-hatch", "zigzag", "solid"]),
          angle: pick([0, 0.5, Math.PI / 3, 4]),
        }),
      );
    }
  }
};

variants((v) => baseElement("rectangle", v));
variants((v) => baseElement("rectangle", { ...v, width: 8, height: 30 }));
variants((v) => baseElement("diamond", { ...v, width: 40, height: 16, roundness: { type: 2 } }));
variants((v) => baseElement("ellipse", { ...v, width: 120, height: 7 }));
variants((v) => baseElement("ellipse", { ...v, width: 300, height: 200 }));
variants((v) => linear("line", [[0, 0], [100, 40]], v));
variants((v) => linear("line", [[0, 0], [4, 3]], v));
variants((v) => linear("line", [[0, 0], [60, -30], [120, 10], [3, 2]], { ...v, roundness: { type: 2 } }));
variants((v) => linear("line", [[0, 0], [60, -30], [120, 10], [3, 2]], v));
variants((v) => linear("line", [[0, 0], [17, 9], [30, -4]], { ...v, roundness: { type: 2 } }));
variants((v) => linear("arrow", [[0, 0], [150, 60]], v));
variants((v) => linear("arrow", [[0, 0], [80, 120], [200, 90], [260, -40]], { ...v, roundness: { type: 2 } }));
variants((v) => linear("arrow", [[0, 0], [12, 30], [-20, 41]], { ...v, roundness: { type: 2 } }));
variants((v) => linear("arrow", [[0, 0], [12, 30], [-20, 41]], v));

const elementCases = elements.map((element) => {
  resetMathRandom();
  const options = generateRoughOptions(element as any);
  const generator = new RoughGenerator();
  let call: Call;
  const w = element.width;
  const h = element.height;
  switch (element.type) {
    case "rectangle":
      call = { method: "rectangle", args: [0, 0, w, h] };
      break;
    case "ellipse":
      call = { method: "ellipse", args: [w / 2, h / 2, w, h] };
      break;
    case "diamond": {
      const [topX, topY, rightX, rightY, bottomX, bottomY, leftX, leftY] = getDiamondPoints(element as any);
      call = {
        method: "polygon",
        args: [[[topX, topY], [rightX, rightY], [bottomX, bottomY], [leftX, leftY]]],
      };
      break;
    }
    default:
      // generateLinearElementShape in bounds.ts
      call = {
        method: element.roundness ? "curve" : options.fill ? "polygon" : "linearPath",
        args: [element.points],
      };
  }
  const shape = (generator as any)[call.method](...call.args, options);
  const ops = getCurvePathOps(shape);
  const cx = element.x + w / 2;
  const cy = element.y + h / 2;
  const transformXY = ([x, y]: Pt) =>
    pointRotateRads(pointFrom(element.x + x, element.y + y), pointFrom(cx, cy), element.angle);
  return {
    element,
    options: JSON.parse(JSON.stringify(options)),
    call,
    shape: shape.shape,
    sets: encodeSets(shape.sets),
    bounds: getMinMaxXYFromCurvePathOps(ops).map(num),
    rotatedBounds: getMinMaxXYFromCurvePathOps(ops, transformXY as any).map(num),
  };
});

// -- write -------------------------------------------------------------------

// a few MB of op data: gzipped
fs.writeFileSync(
  path.join(OUT_DIR, "generator.json.gz"),
  zlib.gzipSync(JSON.stringify({ mathRandomSeed: MATH_RANDOM_SEED, cases }), { level: 9 }),
);
fs.writeFileSync(
  path.join(OUT_DIR, "elements.json"),
  JSON.stringify({ mathRandomSeed: MATH_RANDOM_SEED, cases: elementCases }),
);
console.log(`${cases.length} generator cases, ${elementCases.length} element cases -> ${OUT_DIR}`);
