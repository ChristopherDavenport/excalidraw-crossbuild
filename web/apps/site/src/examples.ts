// The example drawings, made through the library: skeletons (upstream's
// `convertToExcalidrawElements` input) and a generated file.
import { ExcalidrawDocument, type ExcalidrawDocumentLike } from "excalidraw-crossbuild-web";

type Skeleton = Record<string, unknown>;

function fromSkeleton(skeleton: Skeleton[]): ExcalidrawDocumentLike {
  const doc = ExcalidrawDocument.newEmpty(undefined);
  doc.insertSkeleton(JSON.stringify(skeleton), 0, 0);
  // the drawing is the starting point, not an edit
  doc.clearSelection();
  doc.clearHistory();
  return doc;
}

function box(id: string, type: string, x: number, y: number, text: string, color: string, more: Skeleton = {}): Skeleton {
  return {
    id, type, x, y, width: 220, height: 90,
    backgroundColor: color, fillStyle: "solid", roundness: type === "rectangle" ? { type: 3 } : null,
    label: { text, fontSize: 20 },
    ...more,
  };
}

function arrow(start: string, end: string, x: number, y: number, dx: number, dy: number, more: Skeleton = {}): Skeleton {
  return { type: "arrow", x, y, points: [[0, 0], [dx, dy]], start: { id: start }, end: { id: end }, ...more };
}

function welcome(): ExcalidrawDocumentLike {
  return fromSkeleton([
    { type: "text", x: 60, y: 0, text: "One Rust core, three platforms", fontSize: 36 },
    box("core", "rectangle", 310, 90, "Rust core", "#ffc9c9", { fillStyle: "hachure", strokeWidth: 4 }),
    box("kotlin", "rectangle", 0, 300, "Kotlin\nAndroid", "#b2f2bb"),
    box("swift", "rectangle", 310, 300, "Swift\niOS and macOS", "#ffd8a8"),
    box("ts", "rectangle", 620, 300, "TypeScript\nWebAssembly", "#a5d8ff"),
    arrow("core", "kotlin", 340, 185, -190, 110),
    arrow("core", "swift", 420, 185, 0, 110),
    arrow("core", "ts", 500, 185, 190, 110),
    box("here", "ellipse", 620, 480, "You are here", "#ffec99", { fillStyle: "cross-hatch", height: 100 }),
    arrow("here", "ts", 730, 475, 0, -80, { strokeStyle: "dashed", strokeColor: "#1971c2" }),
    {
      type: "text", x: 0, y: 470, fontSize: 20, strokeColor: "#5f3dc4",
      text: "Try it:\n- drag a box: its arrows follow\n- double-click anything to type\n- draw something, then undo it\n- drop an image here",
    },
  ]);
}

function fonts(): ExcalidrawDocumentLike {
  const families: [number, string][] = [
    [5, "Excalifont"],
    [6, "Nunito"],
    [8, "Comic Shanns"],
    [7, "Heading font"],
    [3, "Code font"],
  ];
  return fromSkeleton(
    families.flatMap(([fontFamily, name], i) => [
      { type: "text", x: 0, y: i * 110, text: name, fontSize: 16, fontFamily, strokeColor: "#868e96" },
      { type: "text", x: 0, y: i * 110 + 26, text: "Café, naïve façade, œuvre: 0123", fontSize: 36, fontFamily },
    ]),
  );
}

/** 5,000 shapes: only those on screen are asked for and drawn. */
function many(): ExcalidrawDocumentLike {
  const types = ["rectangle", "ellipse", "diamond"];
  const colors = ["#ffc9c9", "#b2f2bb", "#a5d8ff", "#ffec99", "transparent"];
  const elements = Array.from({ length: 5000 }, (_, i) => ({
    id: `s${i}`, type: types[i % 3], seed: i + 1,
    x: (i % 80) * 130, y: Math.floor(i / 80) * 110, width: 100, height: 80, angle: ((i * 7) % 13) / 40,
    backgroundColor: colors[(i * i * 7 + (i >> 4)) % 5], fillStyle: i % 2 ? "hachure" : "solid",
  }));
  const file = JSON.stringify({ type: "excalidraw", version: 2, elements });
  return ExcalidrawDocument.open(new TextEncoder().encode(file).buffer as ArrayBuffer);
}

export const EXAMPLES: Record<string, () => ExcalidrawDocumentLike> = {
  Welcome: welcome,
  Fonts: fonts,
  "5,000 shapes": many,
  "Empty canvas": () => ExcalidrawDocument.newEmpty(undefined),
};
