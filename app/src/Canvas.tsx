import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { ApiError, Clip, NewNote, Note, Page, Pen, Rect, Region, XY } from "./api";
import { api, pageUrl, previousUrl } from "./api";
import { t, type Key } from "./i18n";
import { Pause, Play, SkipBack, SkipForward } from "lucide-react";

export type Tool = "region" | "point" | "box" | "arrow" | "draw" | "hide" | "move";
/** Comparing with the round before: off, the two side by side, or one over the other with a divider. */
export type Compare = "off" | "side" | "slider";

/** Space between the two screenshots side by side, in page pixels. */
const COMPARE_GAP = 48;

type View = { scale: number; ox: number; oy: number };

type Pending = {
  note: NewNote;
  anchor: XY; // image coordinates the popover opens below
  above?: number; // image y it opens above when there is no room below
  label: string;
  /** Putting this note somewhere else (answering whether it belongs to a moved block), not adding one. */
  placing?: string;
  question?: { n: number | null };
  error?: string;
};

type Mode =
  | { type: "idle" }
  | { type: "pan"; sx: number; sy: number; ox: number; oy: number }
  | { type: "press"; at: XY; sx: number; sy: number; target: Rect | null }
  | { type: "box"; a: XY; b: XY }
  | { type: "arrow"; a: XY; b: XY }
  | { type: "draw"; points: XY[] }
  | { type: "drag"; from: Rect; start: XY; now: XY }
  | { type: "resize"; rect: Rect; handle: string; start: XY; now: XY }
  // Dragging a note's number moves the note; a handle resizes a box or moves an arrow's end.
  | { type: "pin"; id: string; start: XY; now: XY; sx: number; sy: number; moved: boolean }
  | { type: "reshape"; id: string; handle: string; start: XY; now: XY }
  | { type: "divider" };

type Props = {
  page: Page;
  tool: Tool;
  compare: Compare;
  onCompare(compare: Compare): void;
  selectedId: string | null;
  fitSignal: number;
  /** Zoom in, out or to 100% (the size the zoom readout calls 100%), around the middle of the canvas. */
  zoomSignal: { step: "in" | "out" | "actual"; n: number } | null;
  /** What the draw tool draws with. */
  pen: Pen;
  onPen(pen: Pen): void;
  onSelect(id: string | null): void;
  addNote(note: NewNote, comment: string, ownership?: "child" | "standalone"): Promise<ApiError | null>;
  placeNote(id: string, note: NewNote, ownership?: "child" | "standalone"): Promise<ApiError | null>;
  moveBlock(from: Rect, to: Rect): Promise<ApiError | null>;
  snapRect(rect: Rect): Promise<Rect | null>;
  /** The page holding a note's attached image, while it is in the review. */
  referenceOf(id: string): Page | null;
  /** Pixelate an area for good: private data the agent should not see. */
  hideArea(rect: Rect): void;
  /** Smart select is on: only its answers are offered while hovering. */
  smartReady: boolean;
  /** Pixels at the top that a bar over the canvas covers (the choice bar): fitting leaves them free. */
  topInset?: number;
  onPointer(p: XY | null): void;
  onZoom(z: number): void;
};

const HANDLES = ["nw", "n", "ne", "e", "se", "s", "sw", "w"] as const;
const DRAG_THRESHOLD = 4;

const contains = (r: Rect, p: XY) => p.x >= r.x && p.y >= r.y && p.x < r.x + r.w && p.y < r.y + r.h;
const same = (a: Rect, b: Rect) => a.x === b.x && a.y === b.y && a.w === b.w && a.h === b.h;

function fromCorners(a: XY, b: XY): Rect {
  const x = Math.min(a.x, b.x);
  const y = Math.min(a.y, b.y);
  return { x, y, w: Math.abs(a.x - b.x), h: Math.abs(a.y - b.y) };
}

function clipRect(r: Rect, w: number, h: number): Rect {
  const x = Math.max(0, r.x);
  const y = Math.max(0, r.y);
  return { x, y, w: Math.max(0, Math.min(w, r.x + r.w) - x), h: Math.max(0, Math.min(h, r.y + r.h) - y) };
}

/** The part of r inside area. */
function clipTo(r: Rect, area: Rect): Rect {
  const x = Math.max(area.x, r.x);
  const y = Math.max(area.y, r.y);
  return { x, y, w: Math.max(0, Math.min(area.x + area.w, r.x + r.w) - x), h: Math.max(0, Math.min(area.y + area.h, r.y + r.h) - y) };
}

function resized(r: Rect, handle: string, dx: number, dy: number): Rect {
  let { x, y, w, h } = r;
  if (handle.includes("w")) {
    x += dx;
    w -= dx;
  }
  if (handle.includes("e")) w += dx;
  if (handle.includes("n")) {
    y += dy;
    h -= dy;
  }
  if (handle.includes("s")) h += dy;
  if (w < 4) {
    if (handle.includes("w")) x -= 4 - w;
    w = 4;
  }
  if (h < 4) {
    if (handle.includes("n")) y -= 4 - h;
    h = 4;
  }
  return { x: Math.round(x), y: Math.round(y), w: Math.round(w), h: Math.round(h) };
}

function handlePoint(r: Rect, handle: string): XY {
  const x = handle.includes("w") ? r.x : handle.includes("e") ? r.x + r.w : r.x + r.w / 2;
  const y = handle.includes("n") ? r.y : handle.includes("s") ? r.y + r.h : r.y + r.h / 2;
  return { x, y };
}

function iou(a: Rect, b: Rect): number {
  const x = Math.max(0, Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x));
  const y = Math.max(0, Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y));
  const i = x * y;
  return i / (a.w * a.h + b.w * b.h - i);
}

/** The box around a line's points. */
function boundsOf(points: XY[]): Rect {
  const xs = points.map((p) => p.x);
  const ys = points.map((p) => p.y);
  const x = Math.min(...xs);
  const y = Math.min(...ys);
  return { x, y, w: Math.max(...xs) - x + 1, h: Math.max(...ys) - y + 1 };
}

/** The area a note marks, to find the frame it is on. */
function noteArea(n: Note): Rect | null {
  if (n.kind === "point" && n.at) return { ...n.at, w: 1, h: 1 };
  if (n.kind === "move" && n.from) return n.from as Rect;
  return n.rect ?? null;
}

/** The frame an area is on: the one holding all of it, else the one under its centre (as feedback.rs does). */
function frameOf(clips: Clip[], area: Rect): { clip: number; frame: number } | null {
  const c = { x: area.x + Math.floor(area.w / 2), y: area.y + Math.floor(area.h / 2) };
  let under: { clip: number; frame: number } | null = null;
  for (let ci = 0; ci < clips.length; ci++)
    for (let fi = 0; fi < clips[ci].frames.length; fi++) {
      const f = clips[ci].frames[fi];
      if (area.x >= f.x && area.y >= f.y && area.x + area.w <= f.x + f.w && area.y + area.h <= f.y + f.h) return { clip: ci, frame: fi };
      if (!under && contains(f, c)) under = { clip: ci, frame: fi };
    }
  return under;
}

/** The draw tool's pens: the colors, and each size's width on screen. */
export const PEN_COLORS: { color: string; name: Key }[] = [
  { color: "#e5484d", name: "pen.red" },
  { color: "#ff9f0a", name: "pen.orange" },
  { color: "#30d158", name: "pen.green" },
  { color: "#0a84ff", name: "pen.blue" },
  { color: "#7c6cff", name: "pen.purple" },
  { color: "#ffffff", name: "pen.white" },
];
const PEN_WIDTH: Record<Pen["size"], number> = { thin: 1.5, medium: 3, thick: 6 };

/** Where an arrow or a stroke note starts. */
function lineStart(n: Note): XY | null {
  if (n.kind === "arrow" && n.from) return n.from as XY;
  if (n.kind === "stroke" && n.points?.length) return { x: n.points[0][0], y: n.points[0][1] };
  return null;
}

/** A note as the request that places it again; `null` for what is not placed this way (moves, page notes). */
function asNewNote(n: Note): NewNote | null {
  if (n.kind === "point" && n.at) return { kind: "point", at: n.at };
  if (n.kind === "region" && n.rect) return { kind: "rect", rect: n.rect };
  if (n.kind === "arrow" && n.from && n.to) return { kind: "arrow", from: n.from as XY, to: n.to };
  if (n.kind === "stroke" && n.points) return { kind: "stroke", points: n.points.map(([x, y]) => ({ x, y })), pen: n.pen };
  return null;
}

/** The box around a note being placed. */
function placedBounds(n: NewNote): Rect {
  if (n.kind === "point") return { ...n.at, w: 1, h: 1 };
  if (n.kind === "rect") return n.rect;
  if (n.kind === "arrow") return boundsOf([n.from, n.to]);
  if (n.kind === "stroke") return boundsOf(n.points);
  return { x: 0, y: 0, w: 0, h: 0 };
}

/** A note moved by dx, dy, kept whole inside area (the page, or the frame the player shows). */
function shifted(n: NewNote, dx: number, dy: number, area: Rect): NewNote {
  const b = placedBounds(n);
  dx = Math.max(area.x - b.x, Math.min(area.x + area.w - b.x - b.w, dx));
  dy = Math.max(area.y - b.y, Math.min(area.y + area.h - b.y - b.h, dy));
  const by = (p: XY): XY => ({ x: p.x + dx, y: p.y + dy });
  if (n.kind === "point") return { kind: "point", at: by(n.at) };
  if (n.kind === "rect") return { kind: "rect", rect: { ...n.rect, x: n.rect.x + dx, y: n.rect.y + dy } };
  if (n.kind === "arrow") return { kind: "arrow", from: by(n.from), to: by(n.to) };
  if (n.kind === "stroke") return { kind: "stroke", points: n.points.map(by), pen: n.pen };
  return n;
}

/** How a note shows while it is being placed. */
function withShape(n: Note, s: NewNote): Note {
  if (s.kind === "point") return { ...n, at: s.at };
  if (s.kind === "rect") return { ...n, rect: s.rect };
  if (s.kind === "arrow") return { ...n, from: s.from, to: s.to, rect: boundsOf([s.from, s.to]) };
  if (s.kind === "stroke") return { ...n, points: s.points.map((p) => [p.x, p.y] as [number, number]), rect: boundsOf(s.points) };
  return n;
}

const ARROW_KEYS: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };

/** Regions under a point, smallest first (the wheel steps outwards). */
function levelsAt(regions: Region[], p: XY): Region[] {
  const out: Region[] = [];
  for (const r of regions) if (contains(r.rect, p) && !out.some((o) => same(o.rect, r.rect))) out.push(r);
  return out.sort((a, b) => a.rect.w * a.rect.h - b.rect.w * b.rect.h);
}

export function Canvas(props: Props) {
  const { page } = props;
  const previous = page.previous;
  const [player, setPlayer] = useState(false);
  // The player shows one frame; comparing is for whole pages.
  const compare: Compare = previous && !player ? props.compare : "off";
  const tool = props.tool;
  const [split, setSplit] = useState(0.5);
  // Side by side, the previous screenshot sits to the left of the current one.
  const beforeX = previous && compare === "side" ? -(previous.size.w + COMPARE_GAP) : 0;
  const host = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  // The view the last fit set, to tell whether the person zoomed since.
  const lastFit = useRef<View | null>(null);
  // Animated pages: the whole sheet, or one frame at a time.
  const clips = page.animation?.clips ?? null;
  const [clipIndex, setClipIndex] = useState(0);
  const [frameIndex, setFrameIndex] = useState(0);
  const [playing, setPlaying] = useState(false);
  const clip = clips && player ? clips[Math.min(clipIndex, clips.length - 1)] : null;
  const frame = clip ? clip.frames[Math.min(frameIndex, clip.frames.length - 1)] : null;
  // The view is kept relative to the frame shown, so stepping frames keeps the sprite in place.
  const [base, setBase] = useState<View>({ scale: 1, ox: 0, oy: 0 });
  const shift = frame ? { x: frame.x, y: frame.y } : { x: 0, y: 0 };
  const view: View = { scale: base.scale, ox: base.ox - shift.x * base.scale, oy: base.oy - shift.y * base.scale };
  const setView = (next: View | ((v: View) => View)) =>
    setBase((b) => {
      const current = { scale: b.scale, ox: b.ox - shift.x * b.scale, oy: b.oy - shift.y * b.scale };
      const v = typeof next === "function" ? next(current) : next;
      return { scale: v.scale, ox: v.ox + shift.x * v.scale, oy: v.oy + shift.y * v.scale };
    });
  const [pointer, setPointer] = useState<XY | null>(null);
  const [level, setLevel] = useState(0);
  const [mode, setMode] = useState<Mode>({ type: "idle" });
  const [pending, setPending] = useState<Pending | null>(null);
  const [comment, setComment] = useState("");
  const [busy, setBusy] = useState(false);
  const [selRect, setSelRect] = useState<Rect | null>(null);
  const [space, setSpace] = useState(false);
  const [hoverPin, setHoverPin] = useState<string | null>(null);
  // Smart select's answer for the last point asked, and whether a question is in flight.
  // Answers are tagged with the page and look they were asked about: a reply that
  // arrives after switching pages (or moving a block) belongs to another image.
  const [smart, setSmart] = useState<{ key: string; at: XY; rects: Rect[]; best: number } | null>(null);
  const pageKey = `${page.id}\u0000${page.look}`;
  const currentKey = useRef(pageKey);
  currentKey.current = pageKey;
  const asking = useRef(false);
  const wanted = useRef<{ key: string; id: string; at: XY } | null>(null);
  const editor = useRef<HTMLTextAreaElement>(null);
  // Arrow keys nudge the selected note; the steps add up and are saved together once they stop.
  // A nudge keeps where it started and how to save it, so it can still be saved after leaving the page.
  type Nudge = { id: string; page: string; base: NewNote; area: Rect; save: Props["placeNote"]; dx: number; dy: number };
  const [nudge, setNudge] = useState<Nudge | null>(null);
  const nudgeTimer = useRef<number | undefined>(undefined);
  const saving = useRef(false);
  // A note just put somewhere else shows there until the project says so.
  const [settling, setSettling] = useState<{ id: string; note: NewNote } | null>(null);
  const latest = useRef({ props, nudge, area: { x: 0, y: 0, w: 0, h: 0 } as Rect });

  // Coming back to the window while writing a comment: keep writing it, rather
  // than have the next letters switch tools.
  useEffect(() => {
    if (!pending) return;
    const back = () => requestAnimationFrame(() => editor.current?.focus());
    window.addEventListener("focus", back);
    return () => window.removeEventListener("focus", back);
  }, [pending]);

  useLayoutEffect(() => {
    const el = host.current!;
    const ro = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const fit = useCallback(() => {
    if (!size.w) return;
    const pad = 40;
    if (frame) {
      // A frame is small: let pixel art grow up to 12x.
      lastFit.current = null;
      const scale = Math.min((size.w - pad * 2) / frame.w, (size.h - pad * 2 - 56) / frame.h, 12);
      setView({ scale, ox: (size.w - frame.w * scale) / 2 - frame.x * scale, oy: (size.h - 56 - frame.h * scale) / 2 - frame.y * scale });
      return;
    }
    // Side by side fits both screenshots.
    const left = beforeX;
    const w = page.size.w - left;
    const h = Math.max(page.size.h, compare === "side" && previous ? previous.size.h : 0);
    // The before/after bar and the choice bar sit over the top of the canvas.
    const inset = (previous && !player ? 44 : 0) + (props.topInset ?? 0);
    const scale = Math.min((size.w - pad * 2) / w, (size.h - inset - pad * 2) / h, 2);
    const fitted = { scale, ox: (size.w - w * scale) / 2 - left * scale, oy: inset + Math.max(pad, (size.h - inset - h * scale) / 2) };
    lastFit.current = fitted;
    setView(fitted);
  }, [size.w, size.h, page.size.w, page.size.h, beforeX, compare, previous, frame?.w, frame?.h, player, props.topInset]); // eslint-disable-line react-hooks/exhaustive-deps

  // Fit on a new page or screenshot, on request, or when the view changes.
  useEffect(fit, [page.id, page.size.w, page.size.h, props.fitSignal, size.w > 0, compare, player, clipIndex, props.topInset]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    const z = props.zoomSignal;
    if (!z || !size.w) return;
    setView((v) => {
      const target = z.step === "actual" ? 1 / page.pixelRatio : v.scale * (z.step === "in" ? 1.25 : 0.8);
      const scale = Math.min(frame ? 40 : 8, Math.max(0.05, target));
      const cx = size.w / 2;
      const cy = size.h / 2;
      return { scale, ox: cx - ((cx - v.ox) / v.scale) * scale, oy: cy - ((cy - v.oy) / v.scale) * scale };
    });
  }, [props.zoomSignal]); // eslint-disable-line react-hooks/exhaustive-deps

  // A resized window refits the page, unless the person zoomed or panned since.
  useEffect(() => {
    const last = lastFit.current;
    if (last && view.scale === last.scale && view.ox === last.ox && view.oy === last.oy) fit();
  }, [size.w, size.h]); // eslint-disable-line react-hooks/exhaustive-deps

  // A new page (or a new screenshot of it) starts on its sheet.
  useEffect(() => {
    setPlayer(false);
    setPlaying(false);
    setClipIndex(0);
    setFrameIndex(0);
  }, [page.id, page.size.w, page.size.h]);

  // Playback, with each frame's own delay.
  useEffect(() => {
    if (!playing || !clip || pending) return;
    const timer = setTimeout(() => setFrameIndex((f) => (f + 1) % clip.frames.length), clip.delaysMs[frameIndex] ?? 100);
    return () => clearTimeout(timer);
  }, [playing, clip, frameIndex, pending]);

  // J / K / L: previous frame, play or pause, next frame (as in video editors).
  useEffect(() => {
    if (!clips) return;
    const key = (e: KeyboardEvent) => {
      if (e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement || e.ctrlKey || e.metaKey || e.altKey) return;
      const k = e.key.toLowerCase();
      if (!["j", "k", "l"].includes(k)) return;
      // The animation list keeps no keys: letters there would jump between animations.
      if (e.target instanceof HTMLSelectElement) e.target.blur();
      e.preventDefault();
      e.stopImmediatePropagation();
      setPlayer(true);
      const count = clips[Math.min(clipIndex, clips.length - 1)].frames.length;
      if (k === "k") setPlaying((p) => !p);
      else {
        setPlaying(false);
        setFrameIndex((f) => (f + (k === "l" ? 1 : count - 1)) % count);
      }
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [clips, clipIndex]);

  useEffect(() => {
    setPending(null);
    setSelRect(null);
    setMode({ type: "idle" });
    // Steps not saved yet still count: save them on the page they were made on.
    window.clearTimeout(nudgeTimer.current);
    const n = latest.current.nudge;
    if (n && n.page !== page.id && (n.dx || n.dy)) void n.save(n.id, shifted(n.base, n.dx, n.dy, n.area));
    setNudge(null);
  }, [page.id]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => props.onZoom(Math.round(view.scale * page.pixelRatio * 100)), [view.scale, page.pixelRatio]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    const down = (e: KeyboardEvent) => {
      if (e.code === "Space" && !(e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement)) setSpace(true);
      if (e.key === "Escape") {
        setPending(null);
        setSelRect(null);
        setMode({ type: "idle" });
        latest.current.props.onSelect(null);
      }
    };
    const up = (e: KeyboardEvent) => e.code === "Space" && setSpace(false);
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    return () => {
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
    };
  }, []);

  const toImage = (cx: number, cy: number): XY => {
    const r = host.current!.getBoundingClientRect();
    return { x: Math.floor((cx - r.left - view.ox) / view.scale), y: Math.floor((cy - r.top - view.oy) / view.scale) };
  };
  const sx = (x: number) => view.ox + x * view.scale;
  const sy = (y: number) => view.oy + y * view.scale;
  const inside = (p: XY) => p.x >= 0 && p.y >= 0 && p.x < page.size.w && p.y < page.size.h;
  const clampIn = (p: XY): XY => ({ x: Math.max(0, Math.min(page.size.w - 1, p.x)), y: Math.max(0, Math.min(page.size.h - 1, p.y)) });

  const levels = useMemo(() => {
    if (!pointer || !inside(pointer)) return [];
    if (frame && !contains(frame, pointer)) return [];
    if (!props.smartReady) return levelsAt(page.regions, pointer);
    // Smart select on: show its latest answer while the pointer stays on that object;
    // between answers show nothing rather than the detector's guesses.
    if (!smart || smart.key !== pageKey) return [];
    // In the player, only what fits in the frame shown.
    const objects = smart.rects.filter(
      (r) => contains(r, pointer) && (!frame || (r.x >= frame.x && r.y >= frame.y && r.x + r.w <= frame.x + frame.w && r.y + r.h <= frame.y + frame.h)),
    );
    if (!objects.length || !contains(smart.rects[0], pointer)) return [];
    return objects.map((rect) => ({ rect, label: "" }));
  }, [pointer, page.regions, smart, pageKey, props.smartReady]); // eslint-disable-line react-hooks/exhaustive-deps

  // Ask smart select about the latest pointer position, one question at a time.
  // Ask smart select about the latest pointer position, one question at a time.
  const ask = useCallback((q: { key: string; id: string; at: XY }) => {
    wanted.current = q;
    if (asking.current) return;
    asking.current = true;
    api
      .objectsAt(q.id, q.at.x, q.at.y)
      .then((found) => {
        if (!found || q.key !== currentKey.current) return;
        const { rects, best } = found;
        setSmart((prev) => {
          // A different object under the pointer starts at the model's best guess;
          // the same object keeps the level the wheel chose.
          const before = prev?.key === q.key ? prev.rects[0] : undefined;
          if (!before || !rects[0] || iou(before, rects[0]) < 0.9) setLevel(best);
          return { key: q.key, at: q.at, rects, best };
        });
      })
      .catch(() => undefined)
      .finally(() => {
        asking.current = false;
        const next = wanted.current;
        if (next && next !== q && next.key === currentKey.current) ask(next);
      });
  }, []);
  useEffect(() => setSmart(null), [page.id, page.look]);
  // In the player, the notes on the frame shown.
  const visibleNotes =
    frame && clips
      ? page.notes.filter((n) => {
          const area = noteArea(n);
          const at = area && frameOf(clips, area);
          return at && at.clip === clipIndex && at.frame === frameIndex;
        })
      : page.notes;
  const hovered = levels.length ? levels[Math.min(level, levels.length - 1)] : null;
  // Over a pin, the pin and its comment are what the person looks at.
  const picking = (tool === "region" || tool === "move") && compare !== "slider" && mode.type === "idle" && !pending && !hoverPin;

  function open(note: NewNote, anchor: XY, label: string, above?: number) {
    if (above === undefined && note.kind === "rect") above = note.rect.y;
    setPending({ note, anchor, label, above });
    setComment("");
    // Opened from a pointer press (Point tool), the press would then focus the
    // canvas and take the caret away from the comment: focus it after.
    setTimeout(() => editor.current?.focus(), 0);
  }

  async function submit(ownership?: "child" | "standalone") {
    if (!pending || busy) return;
    setBusy(true);
    const error = pending.placing
      ? await props.placeNote(pending.placing, pending.note, ownership)
      : await props.addNote(pending.note, comment, ownership);
    setBusy(false);
    if (!error) {
      setPending(null);
      return;
    }
    if (error.code === "parent_unconfirmed") {
      const overlapping = page.notes.find((n) => n.kind === "move");
      setPending({ ...pending, question: { n: overlapping?.n ?? null }, error: undefined });
    } else setPending({ ...pending, error: error.message });
  }

  /** Saves a note's new place; asks first when it now half covers a moved block. */
  async function place(id: string, note: NewNote, save = latest.current.props.placeNote) {
    const on = latest.current.props.page.id;
    setSettling({ id, note });
    saving.current = true;
    const error = await save(id, note).finally(() => (saving.current = false));
    setSettling(null);
    // The question belongs to the page the note is on: after leaving it, the note stays where it was.
    if (error?.code !== "parent_unconfirmed" || latest.current.props.page.id !== on) return;
    const n = latest.current.props.page.notes.find((x) => x.id === id);
    const b = placedBounds(note);
    const overlapping = latest.current.props.page.notes.find((x) => x.kind === "move");
    setPending({ note, anchor: { x: b.x, y: b.y + b.h }, above: b.y, label: n ? t(`kind.${n.kind}`) : "", placing: id, question: { n: overlapping?.n ?? null } });
  }

  function commitNudge() {
    const n = latest.current.nudge;
    if (!n || (!n.dx && !n.dy)) return setNudge(null);
    // One save at a time: steps made meanwhile wait for the next one.
    if (saving.current) {
      window.clearTimeout(nudgeTimer.current);
      nudgeTimer.current = window.setTimeout(commitNudge, 200);
      return;
    }
    const to = shifted(n.base, n.dx, n.dy, n.area);
    void place(n.id, to, n.save).then(() =>
      // Keys pressed while it was saving still count, from where it was saved.
      setNudge((prev) => {
        if (!prev || prev.id !== n.id || prev.page !== n.page) return prev;
        const left = { ...prev, base: to, dx: prev.dx - n.dx, dy: prev.dy - n.dy };
        return left.dx || left.dy ? left : null;
      }),
    );
  }

  const selectedNote = page.notes.find((n) => n.id === props.selectedId);
  const placeable = selectedNote && asNewNote(selectedNote) ? selectedNote.id : null;
  // Where a note may go: the page, or in the player the frame shown.
  const area: Rect = frame ?? { x: 0, y: 0, w: page.size.w, h: page.size.h };
  const onFrame = !frame || (!!placeable && visibleNotes.some((n) => n.id === placeable));
  const nudgeable = placeable && !pending && tool !== "move" && compare !== "slider" && onFrame ? placeable : null;
  latest.current = { props, nudge, area };
  useEffect(() => {
    if (!nudgeable) return;
    const placeable = nudgeable;
    const key = (e: KeyboardEvent) => {
      const step = ARROW_KEYS[e.key];
      const typing = e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement;
      if (!step || typing || e.ctrlKey || e.metaKey || e.altKey) return;
      e.preventDefault();
      const k = e.shiftKey ? 10 : 1;
      const { props: now, nudge: prev } = latest.current;
      if (prev && prev.id !== placeable && (prev.dx || prev.dy)) {
        // Another note's steps are waiting: save them first.
        if (saving.current) return;
        commitNudge();
      }
      const note = now.page.notes.find((x) => x.id === placeable);
      const shape = note && asNewNote(note);
      if (!shape) return;
      setNudge((p) => {
        const from = p?.id === placeable && p.page === now.page.id ? p : { id: placeable, page: now.page.id, base: shape, area: latest.current.area, save: now.placeNote, dx: 0, dy: 0 };
        return { ...from, dx: from.dx + step[0] * k, dy: from.dy + step[1] * k };
      });
      window.clearTimeout(nudgeTimer.current);
      nudgeTimer.current = window.setTimeout(commitNudge, 400);
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [nudgeable]); // eslint-disable-line react-hooks/exhaustive-deps

  function onReshapeDown(e: React.PointerEvent, id: string, handle: string) {
    e.stopPropagation();
    if (e.button !== 0) return;
    host.current!.setPointerCapture(e.pointerId);
    const p = toImage(e.clientX, e.clientY);
    setMode({ type: "reshape", id, handle, start: p, now: p });
  }

  function onPointerDown(e: React.PointerEvent) {
    if (pending) return;
    host.current!.setPointerCapture(e.pointerId);
    host.current!.focus();
    if (e.button === 1 || space) {
      setMode({ type: "pan", sx: e.clientX, sy: e.clientY, ox: view.ox, oy: view.oy });
      return;
    }
    if (e.button !== 0) return;
    setPlaying(false);
    const p = toImage(e.clientX, e.clientY);
    if (compare === "slider") {
      setSplit(Math.max(0, Math.min(1, p.x / page.size.w)));
      setMode({ type: "divider" });
      return;
    }
    if (tool === "move") {
      const target = hovered?.rect ?? null;
      if (target && inside(p)) {
        setSelRect(target);
        setMode({ type: "drag", from: target, start: p, now: p });
      } else setSelRect(null);
      return;
    }
    if (!inside(p)) {
      props.onSelect(null);
      return;
    }
    if (tool === "point") open({ kind: "point", at: p }, p, t("kind.point"));
    else if (tool === "box" || tool === "hide") setMode({ type: "box", a: p, b: p });
    else if (tool === "arrow") setMode({ type: "arrow", a: p, b: p });
    else if (tool === "draw") setMode({ type: "draw", points: [p] });
    // What is highlighted when the button goes down is what a click selects.
    else setMode({ type: "press", at: p, sx: e.clientX, sy: e.clientY, target: hovered?.rect ?? null });
  }

  function onHandleDown(e: React.PointerEvent, handle: string) {
    if (!selRect) return;
    e.stopPropagation();
    host.current!.setPointerCapture(e.pointerId);
    const p = toImage(e.clientX, e.clientY);
    setMode({ type: "resize", rect: selRect, handle, start: p, now: p });
  }

  function onPointerMove(e: React.PointerEvent) {
    const p = toImage(e.clientX, e.clientY);
    setPointer(p);
    if ((tool === "region" || tool === "move") && compare !== "slider" && mode.type === "idle" && inside(p)) {
      if (!pointer || pointer.x !== p.x || pointer.y !== p.y) ask({ key: pageKey, id: page.id, at: p });
    }
    props.onPointer(inside(p) ? p : null);
    switch (mode.type) {
      case "pan":
        setView((v) => ({ ...v, ox: mode.ox + e.clientX - mode.sx, oy: mode.oy + e.clientY - mode.sy }));
        break;
      case "press":
        if (Math.hypot(e.clientX - mode.sx, e.clientY - mode.sy) > DRAG_THRESHOLD) setMode({ type: "box", a: mode.at, b: p });
        break;
      case "box":
      case "arrow":
        setMode({ ...mode, b: clampIn(p) });
        break;
      case "draw": {
        const q = clampIn(p);
        const last = mode.points[mode.points.length - 1];
        // About one point per 2 screen pixels: enough for the shape, not a flood.
        if (Math.hypot(q.x - last.x, q.y - last.y) * view.scale >= 2) setMode({ ...mode, points: [...mode.points, q] });
        break;
      }
      case "drag":
      case "resize":
      case "reshape":
        setMode({ ...mode, now: p });
        break;
      case "pin":
        setMode({ ...mode, now: p, moved: mode.moved || Math.hypot(e.clientX - mode.sx, e.clientY - mode.sy) > DRAG_THRESHOLD });
        break;
      case "divider":
        setSplit(Math.max(0, Math.min(1, p.x / page.size.w)));
        break;
    }
  }

  async function onPointerUp(e: React.PointerEvent) {
    if (host.current!.hasPointerCapture(e.pointerId)) host.current!.releasePointerCapture(e.pointerId);
    const m = mode;
    setMode({ type: "idle" });
    if (m.type === "press") {
      let target = m.target;
      if (!target && props.smartReady) {
        // Clicked before the hover answer arrived: ask now and take the model's best guess.
        const found = await api.objectsAt(page.id, m.at.x, m.at.y).catch(() => null);
        target = found?.rects[found.best] ?? null;
      }
      if (target) open({ kind: "rect", rect: target, picked: "object" }, { x: target.x, y: target.y + target.h }, t("kind.region"));
      else open({ kind: "point", at: m.at }, m.at, t("kind.point"));
    } else if (m.type === "box") {
      let r = clipRect(fromCorners(m.a, m.b), page.size.w, page.size.h);
      if (r.w < 4 || r.h < 4) return;
      if (tool === "hide") return props.hideArea(r);
      // In Select region a loose box snaps to what it surrounds; Alt keeps it exact.
      // Snapped only when it found something inside: the same box back is the person's own.
      const found = tool === "region" && !e.altKey ? await props.snapRect(r) : null;
      const snapped = found && !same(found, r) ? found : null;
      if (snapped) r = snapped;
      open({ kind: "rect", rect: r, picked: snapped ? "snapped" : undefined }, { x: r.x, y: r.y + r.h }, t("kind.region"));
    } else if (m.type === "arrow") {
      // Too short to be an arrow: a slip of the mouse.
      if (Math.hypot(m.b.x - m.a.x, m.b.y - m.a.y) * view.scale < 12) return;
      const r = boundsOf([m.a, m.b]);
      open({ kind: "arrow", from: m.a, to: m.b }, { x: r.x, y: r.y + r.h }, t("kind.arrow"), r.y);
    } else if (m.type === "draw") {
      const r = boundsOf(m.points);
      if (m.points.length < 2 || Math.max(r.w, r.h) * view.scale < 8) return;
      open({ kind: "stroke", points: m.points, pen: props.pen }, { x: r.x, y: r.y + r.h }, t("kind.stroke"), r.y);
    } else if (m.type === "drag") {
      const dx = m.now.x - m.start.x;
      const dy = m.now.y - m.start.y;
      if (dx || dy) {
        const to = { ...m.from, x: m.from.x + dx, y: m.from.y + dy };
        const error = await props.moveBlock(m.from, to);
        setSelRect(error ? m.from : to);
      }
    } else if (m.type === "pin" || m.type === "reshape") {
      const before = page.notes.find((n) => n.id === m.id);
      if (shaping && shaping.id === m.id && before && JSON.stringify(asNewNote(before)) !== JSON.stringify(shaping.note)) await place(m.id, shaping.note);
    } else if (m.type === "resize") {
      const to = resized(m.rect, m.handle, m.now.x - m.start.x, m.now.y - m.start.y);
      if (!same(to, m.rect)) {
        const error = await props.moveBlock(m.rect, to);
        setSelRect(error ? m.rect : to);
      }
    }
  }

  function onWheel(e: React.WheelEvent) {
    if (e.ctrlKey) {
      const r = host.current!.getBoundingClientRect();
      const cx = e.clientX - r.left;
      const cy = e.clientY - r.top;
      const scale = Math.min(frame ? 40 : 8, Math.max(0.05, view.scale * Math.pow(1.0015, -e.deltaY)));
      setView({ scale, ox: cx - ((cx - view.ox) / view.scale) * scale, oy: cy - ((cy - view.oy) / view.scale) * scale });
    } else if (picking && levels.length > 1 && !e.shiftKey) {
      setLevel((l) => Math.max(0, Math.min(levels.length - 1, Math.min(l, levels.length - 1) + (e.deltaY > 0 ? 1 : -1))));
    } else {
      const dx = e.shiftKey ? e.deltaY : e.deltaX;
      const dy = e.shiftKey ? 0 : e.deltaY;
      setView((v) => ({ ...v, ox: v.ox - dx, oy: v.oy - dy }));
    }
  }

  // Shapes in screen space.
  const R = (r: Rect) => ({ x: sx(r.x), y: sy(r.y), width: r.w * view.scale, height: r.h * view.scale });
  const pinAt = (n: Note): XY | null => {
    const start = lineStart(n);
    if (start) return { x: sx(start.x), y: sy(start.y) };
    return n.at ? { x: sx(n.at.x), y: sy(n.at.y) } : n.rect ? { x: sx(n.rect.x), y: sy(n.rect.y) } : null;
  };
  // Lines in screen space, drawn the same for saved notes, the one being drawn, and the pending one.
  const arrowLine = (key: string, a: XY, b: XY, strong: boolean) => (
    <line key={key} x1={sx(a.x + 0.5)} y1={sy(a.y + 0.5)} x2={sx(b.x + 0.5)} y2={sy(b.y + 0.5)} stroke="var(--accent)" strokeWidth={strong ? 3 : 2} strokeLinecap="round" markerEnd="url(#arrowhead)" />
  );
  const strokeLine = (key: string, points: XY[], strong: boolean, pen?: Pen) => (
    <polyline
      key={key}
      points={points.map((p) => `${sx(p.x + 0.5)},${sy(p.y + 0.5)}`).join(" ")}
      fill="none"
      stroke={pen?.color ?? "var(--accent)"}
      strokeWidth={PEN_WIDTH[pen?.size ?? "medium"] + (strong ? 1 : 0)}
      strokeLinecap="round"
      strokeLinejoin="round"
    />
  );

  const live: Rect | null =
    mode.type === "box"
      ? clipRect(fromCorners(mode.a, mode.b), page.size.w, page.size.h)
      : mode.type === "drag"
        ? { ...mode.from, x: mode.from.x + mode.now.x - mode.start.x, y: mode.from.y + mode.now.y - mode.start.y }
        : mode.type === "resize"
          ? resized(mode.rect, mode.handle, mode.now.x - mode.start.x, mode.now.y - mode.start.y)
          : null;

  // The note being put somewhere else, where it would go.
  const shaping: { id: string; note: NewNote } | null = (() => {
    const baseOf = (id: string) => {
      const n = page.notes.find((x) => x.id === id);
      return n ? asNewNote(n) : null;
    };
    if (mode.type === "pin" && mode.moved) {
      const b = baseOf(mode.id);
      return b && { id: mode.id, note: shifted(b, mode.now.x - mode.start.x, mode.now.y - mode.start.y, area) };
    }
    if (mode.type === "reshape") {
      const b = baseOf(mode.id);
      if (b?.kind === "rect") {
        const r = clipTo(resized(b.rect, mode.handle, mode.now.x - mode.start.x, mode.now.y - mode.start.y), area);
        return { id: mode.id, note: { kind: "rect", rect: r } };
      }
      const end = { x: Math.max(area.x, Math.min(area.x + area.w - 1, mode.now.x)), y: Math.max(area.y, Math.min(area.y + area.h - 1, mode.now.y)) };
      if (b?.kind === "arrow") return { id: mode.id, note: mode.handle === "from" ? { ...b, from: end } : { ...b, to: end } };
      return null;
    }
    if (nudge && nudge.page === page.id) return { id: nudge.id, note: shifted(nudge.base, nudge.dx, nudge.dy, nudge.area) };
    return settling;
  })();
  const shown = shaping ? visibleNotes.map((n) => (n.id === shaping.id ? withShape(n, shaping.note) : n)) : visibleNotes;
  const sel = nudgeable ? shown.find((n) => n.id === nudgeable) : undefined;

  const popoverAt = pending
    ? {
        left: Math.min(Math.max(8, sx(pending.anchor.x)), size.w - 308),
        top: (() => {
          const below = sy(pending.anchor.y) + 8;
          if (below + 200 <= size.h || pending.above === undefined) return Math.min(Math.max(8, below), size.h - 200);
          return Math.max(8, sy(pending.above) - 8 - 190);
        })(),
      }
    : null;

  const selected = props.selectedId;
  const hint = {
    region: "tool.regionHint",
    point: "tool.pointHint",
    box: "tool.boxHint",
    arrow: "tool.arrowHint",
    draw: "tool.drawHint",
    hide: "tool.hideHint",
    move: "tool.moveHint",
  } as const;

  return (
    <div
      ref={host}
      className="canvas"
      tabIndex={-1}
      data-tool={tool}
      data-compare={compare}
      data-panning={mode.type === "pan" || space}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerLeave={() => {
        setPointer(null);
        props.onPointer(null);
      }}
      onWheel={onWheel}
    >
      <div className="stage" style={{ transform: `translate(${view.ox}px, ${view.oy}px) scale(${view.scale})` }}>
        <img
          src={pageUrl(page)}
          width={page.size.w}
          height={page.size.h}
          alt={page.title}
          draggable={false}
          className={frame ? "frame" : undefined}
          style={{
            // Enlarged pixels stay sharp.
            imageRendering: view.scale >= 2 ? "pixelated" : undefined,
            clipPath: frame ? `inset(${frame.y}px ${page.size.w - frame.x - frame.w}px ${page.size.h - frame.y - frame.h}px ${frame.x}px)` : undefined,
          }}
        />
        {previous && compare !== "off" && (
          <img
            className="before"
            src={previousUrl(page)}
            width={previous.size.w}
            height={previous.size.h}
            alt=""
            draggable={false}
            style={{
              left: beforeX,
              // Slider: the previous screenshot covers the current one up to the divider.
              clipPath: compare === "slider" ? `inset(0 ${Math.max(0, previous.size.w - split * page.size.w)}px 0 0)` : undefined,
            }}
          />
        )}
      </div>

      <div className="overlay">
        {previous && compare === "side" && (
          <>
            <div className="compare-label" style={{ left: sx(beforeX), top: sy(0) }}>{t("compare.before")}</div>
            <div className="compare-label now" style={{ left: sx(0), top: sy(0) }}>{t("compare.now")}</div>
          </>
        )}
        {previous && compare === "slider" && (
          <div className="compare-divider" style={{ left: sx(split * page.size.w), top: sy(0), height: page.size.h * view.scale }}>
            <span className="compare-label">{t("compare.before")}</span>
            <span className="compare-label now">{t("compare.now")}</span>
          </div>
        )}
        <svg>
          <defs>
            <marker id="arrowhead" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="5" markerHeight="5" orient="auto-start-reverse">
              <path d="M0,0 L10,5 L0,10 z" fill="var(--accent)" />
            </marker>
          </defs>
          {shown.map((n) =>
            n.kind === "arrow" && n.from && n.to ? (
              arrowLine(n.id, n.from as XY, n.to, n.id === selected)
            ) : n.kind === "stroke" && n.points ? (
              strokeLine(n.id, n.points.map(([x, y]) => ({ x, y })), n.id === selected, n.pen)
            ) : n.kind === "move" && n.from && n.rect ? (
              <g key={n.id}>
                <rect {...R(n.from as Rect)} fill="none" stroke="var(--move)" strokeWidth={1.5} strokeDasharray="5 4" opacity={0.8} />
                <rect {...R(n.rect)} fill={n.id === selected ? "var(--move-soft)" : "none"} stroke="var(--move)" strokeWidth={n.id === selected ? 2.5 : 1.5} />
              </g>
            ) : n.rect ? (
              <g key={n.id}>
                {/* The image the person attached, shown where it should go. */}
                {n.kind === "region" && n.reference && props.referenceOf(n.reference) && (
                  <image {...R(n.rect)} href={pageUrl(props.referenceOf(n.reference)!)} preserveAspectRatio="xMidYMid meet" opacity={0.92} pointerEvents="none" />
                )}
                <rect {...R(n.rect)} fill={n.id === selected ? "var(--accent-soft)" : "none"} stroke="var(--accent)" strokeWidth={n.id === selected ? 2.5 : 1.5} />
              </g>
            ) : null,
          )}
          {picking && hovered && (
            <rect {...R(hovered.rect)} fill={tool === "move" ? "var(--move-soft)" : "var(--accent-soft)"} stroke={tool === "move" ? "var(--move)" : "var(--accent)"} strokeWidth={1.5} />
          )}
          {live && (
            <rect
              {...R(live)}
              fill={tool === "move" ? "var(--move-soft)" : tool === "hide" ? "rgba(10, 11, 12, 0.55)" : "var(--accent-soft)"}
              stroke={tool === "move" ? "var(--move)" : tool === "hide" ? "var(--text-2)" : "var(--accent)"}
              strokeWidth={1.5}
              strokeDasharray={mode.type === "box" ? "4 3" : undefined}
            />
          )}
          {tool === "move" && selRect && !live && (
            <rect {...R(selRect)} fill="none" stroke="var(--move)" strokeWidth={1.5} />
          )}
          {pending && pending.note.kind === "rect" && <rect {...R(pending.note.rect)} fill="var(--accent-soft)" stroke="var(--accent)" strokeWidth={1.5} />}
          {previous && compare === "side" &&
            previous.notes.map((n) => {
              const shift = (p: XY): XY => ({ x: p.x + beforeX, y: p.y });
              if (n.kind === "arrow" && n.from && n.to) return <g key={`before-${n.id}`} className="before-note">{arrowLine(n.id, shift(n.from as XY), shift(n.to), false)}</g>;
              if (n.kind === "stroke" && n.points) return <g key={`before-${n.id}`} className="before-note">{strokeLine(n.id, n.points.map(([x, y]) => shift({ x, y })), false, n.pen)}</g>;
              const r = n.kind === "move" ? (n.from as Rect | undefined) : n.rect;
              return r ? <rect key={`before-${n.id}`} className="before-note" {...R({ ...r, x: r.x + beforeX })} fill="none" strokeWidth={1.5} strokeDasharray="4 3" /> : null;
            })}
          {mode.type === "arrow" && arrowLine("live", mode.a, mode.b, true)}
          {mode.type === "draw" && strokeLine("live", mode.points, true, props.pen)}
          {pending?.note.kind === "arrow" && arrowLine("pending", pending.note.from, pending.note.to, true)}
          {pending?.note.kind === "stroke" && strokeLine("pending", pending.note.points, true, pending.note.pen)}
        </svg>

        {picking && hovered && (
          <div className={`region-tag${tool === "move" ? " move" : ""}`} style={{ left: sx(hovered.rect.x), top: sy(hovered.rect.y) }}>
            {t(tool === "move" ? "tool.move" : "kind.region")}
            {levels.length > 1 && (
              <span className="num">
                {Math.min(level, levels.length - 1) + 1}/{levels.length}
              </span>
            )}
          </div>
        )}

        {tool === "move" && selRect && mode.type === "idle" &&
          HANDLES.map((h) => {
            const p = handlePoint(selRect, h);
            return (
              <div
                key={h}
                className="handle"
                style={{ left: sx(p.x), top: sy(p.y), cursor: `${h}-resize` }}
                onPointerDown={(e) => onHandleDown(e, h)}
              />
            );
          })}

        {shown.map((n) => {
          const at = pinAt(n);
          if (!at) return null;
          return (
            <button
              key={n.id}
              className={`pin canvas-pin${n.kind === "move" ? " move" : ""}`}
              style={{ left: at.x, top: at.y }}
              aria-selected={n.id === selected}
              aria-label={`${t(`kind.${n.kind}`)} ${n.n}`}
              data-placeable={!!asNewNote(n) || undefined}
              data-dragging={(mode.type === "pin" && mode.id === n.id && mode.moved) || undefined}
              onPointerDown={(e) => {
                e.stopPropagation();
                props.onSelect(n.id);
                // Dragging the number puts the note somewhere else.
                if (e.button !== 0 || pending || !asNewNote(n)) return;
                setPlaying(false);
                host.current!.setPointerCapture(e.pointerId);
                const p = toImage(e.clientX, e.clientY);
                setMode({ type: "pin", id: n.id, start: p, now: p, sx: e.clientX, sy: e.clientY, moved: false });
              }}
              onPointerEnter={() => setHoverPin(n.id)}
              onPointerLeave={() => setHoverPin((h) => (h === n.id ? null : h))}
            >
              {n.n}
            </button>
          );
        })}

        {sel?.kind === "region" && sel.rect && mode.type !== "pin" &&
          HANDLES.map((h) => {
            const p = handlePoint(sel.rect!, h);
            return <div key={h} className="handle note" style={{ left: sx(p.x), top: sy(p.y), cursor: `${h}-resize` }} onPointerDown={(e) => onReshapeDown(e, sel.id, h)} />;
          })}
        {sel?.kind === "arrow" && sel.from && sel.to && mode.type !== "pin" &&
          (["from", "to"] as const).map((h) => {
            const p = h === "from" ? (sel.from as XY) : sel.to!;
            return <div key={h} className="handle note" style={{ left: sx(p.x + 0.5), top: sy(p.y + 0.5), cursor: "move" }} onPointerDown={(e) => onReshapeDown(e, sel.id, h)} />;
          })}

        {previous && compare === "side" &&
          previous.notes.map((n) => {
            // On the previous screenshot a moved block is still where it was.
            const at = pinAt(n.kind === "move" && n.from ? { ...n, rect: n.from as Rect } : n);
            if (!at) return null;
            return (
              <button
                key={`before-${n.id}`}
                className="pin canvas-pin before"
                style={{ left: at.x + beforeX * view.scale, top: at.y }}
                aria-label={`${t("compare.before")} ${t(`kind.${n.kind}`)} ${n.n}`}
                onPointerDown={(e) => e.stopPropagation()}
                onPointerEnter={() => setHoverPin(`before:${n.id}`)}
                onPointerLeave={() => setHoverPin((h) => (h === `before:${n.id}` ? null : h))}
              >
                {n.n}
              </button>
            );
          })}

        {!pending &&
          (() => {
            // The comment beside its pin, for the pin under the pointer or the selected note.
            const before = hoverPin?.startsWith("before:") ? previous?.notes.find((x) => `before:${x.id}` === hoverPin) : undefined;
            const n = before ?? page.notes.find((x) => x.id === (hoverPin ?? selected));
            const pin = n && pinAt(before && n.kind === "move" && n.from ? { ...n, rect: n.from as Rect } : n);
            const at = pin && before ? { x: pin.x + beforeX * view.scale, y: pin.y } : pin;
            if (!n || !at || !n.comment) return null;
            const left = Math.min(at.x + 22, size.w - 268);
            return (
              <div className="pin-card" style={{ left, top: at.y - 22 }}>
                {n.comment}
              </div>
            );
          })()}

        {pending && popoverAt && (
          <div className="popover" style={popoverAt} onPointerDown={(e) => e.stopPropagation()}>
            <div className="popover-head">
              <span className="pin">{pending.placing ? (page.notes.find((n) => n.id === pending.placing)?.n ?? "?") : page.notes.length + 1}</span>
              {pending.label}
            </div>
            {pending.question ? (
              <>
                <div className="popover-question">{t("parent.question", { n: pending.question.n ?? "?" })}</div>
                <div className="popover-choices">
                  <button className="btn btn-primary" disabled={busy} onClick={() => submit("child")}>
                    {t("parent.child")}
                  </button>
                  <button className="btn btn-ghost" disabled={busy} onClick={() => submit("standalone")}>
                    {t("parent.standalone")}
                  </button>
                </div>
              </>
            ) : (
              <>
                <textarea
                  ref={editor}
                  className="editor"
                  autoFocus
                  placeholder={t("notes.placeholder")}
                  value={comment}
                  onChange={(e) => setComment(e.target.value)}
                  onKeyDown={(e) => {
                    e.stopPropagation();
                    if (e.key === "Enter" && !e.shiftKey) {
                      e.preventDefault();
                      if (comment.trim()) submit();
                    }
                    if (e.key === "Escape") setPending(null);
                  }}
                />
                <div className="editor-actions">
                  <span>
                    <kbd>Enter</kbd> {t("notes.save").toLowerCase()} · <kbd>Esc</kbd>
                  </span>
                  <span style={{ display: "flex", gap: 6 }}>
                    <button className="btn btn-ghost" onClick={() => setPending(null)}>
                      {t("notes.cancel")}
                    </button>
                    <button className="btn btn-primary" disabled={!comment.trim() || busy} onClick={() => submit()}>
                      {t("notes.save")}
                    </button>
                  </span>
                </div>
              </>
            )}
            {pending.error && <div className="popover-error">{pending.error}</div>}
          </div>
        )}
      </div>

      {clips && (
        <div className="player-bar" onPointerDown={(e) => e.stopPropagation()} onMouseDown={(e) => e.target instanceof HTMLSelectElement || e.preventDefault()}>
          <div className="segmented" role="radiogroup" aria-label={t("player.view")}>
            <button role="radio" aria-checked={!player} tabIndex={-1} onClick={() => { setPlayer(false); setPlaying(false); }}>
              {t("player.sheet")}
            </button>
            <button role="radio" aria-checked={player} tabIndex={-1} onClick={() => setPlayer(true)}>
              {t("player.player")}
            </button>
          </div>
          {player && clip && (
            <>
              <select
                value={clipIndex}
                tabIndex={-1}
                aria-label={t("player.clip")}
                onChange={(e) => {
                  setClipIndex(Number(e.target.value));
                  setFrameIndex(0);
                  e.target.blur();
                }}
              >
                {clips.map((c, i) => (
                  <option key={i} value={i}>
                    {c.name} · {c.frames.length}
                  </option>
                ))}
              </select>
              <button className="icon" tabIndex={-1} title={`${t("player.previous")} (J)`} onClick={() => { setPlaying(false); setFrameIndex((f) => (f + clip.frames.length - 1) % clip.frames.length); }}>
                <SkipBack size={14} />
              </button>
              <button className="icon play" tabIndex={-1} title={`${t(playing ? "player.pause" : "player.play")} (K)`} onClick={() => setPlaying((p) => !p)}>
                {playing ? <Pause size={14} /> : <Play size={14} />}
              </button>
              <button className="icon" tabIndex={-1} title={`${t("player.next")} (L)`} onClick={() => { setPlaying(false); setFrameIndex((f) => (f + 1) % clip.frames.length); }}>
                <SkipForward size={14} />
              </button>
              <span className="frame-count">
                {t("player.frame")} {Math.min(frameIndex, clip.frames.length - 1) + 1} / {clip.frames.length}
              </span>
            </>
          )}
        </div>
      )}

      {previous && !player && (
        <div className="compare-bar" role="radiogroup" aria-label={t("compare.title")} title={t("compare.title")} onPointerDown={(e) => e.stopPropagation()}>
          {(["off", "side", "slider"] as const).map((c) => (
            <button key={c} role="radio" aria-checked={compare === c} tabIndex={-1} onClick={() => props.onCompare(c)}>
              {t(`compare.${c}`)}
            </button>
          ))}
        </div>
      )}

      {!pending && tool === "draw" && !sel && compare !== "slider" ? (
        // Its own clicks: the canvas under it would start a line.
        <div className="hint pen-bar" role="toolbar" aria-label={t("pen.title")} onPointerDown={(e) => e.stopPropagation()} onMouseDown={(e) => e.stopPropagation()}>
          {PEN_COLORS.map((c) => (
            <button
              key={c.color}
              className="pen-swatch"
              aria-pressed={props.pen.color === c.color}
              title={t(c.name)}
              style={{ background: c.color }}
              onClick={() => props.onPen({ ...props.pen, color: c.color })}
            />
          ))}
          <span className="pen-sep" />
          {(["thin", "medium", "thick"] as const).map((size) => (
            <button key={size} className="pen-size" aria-pressed={props.pen.size === size} title={t(`pen.${size}`)} onClick={() => props.onPen({ ...props.pen, size })}>
              <span style={{ height: PEN_WIDTH[size], background: props.pen.color }} />
            </button>
          ))}
          <span className="pen-sep" />
          <span>{t(hint[tool])}</span>
        </div>
      ) : (
        !pending && <div className="hint">{compare === "slider" ? t("compare.sliderHint") : sel ? t("notes.placeHint") : t(hint[tool])}</div>
      )}
    </div>
  );
}
