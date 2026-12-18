import { invoke } from "@tauri-apps/api/core";

export type Rect = { x: number; y: number; w: number; h: number };
export type XY = { x: number; y: number };

export type Note = {
  n: number;
  id: string;
  kind: "point" | "region" | "page" | "move" | "arrow" | "stroke";
  at?: XY;
  /** The marked area; for arrows and strokes, the box around the line. */
  rect?: Rect;
  /** Where a moved block came from, or where an arrow starts. */
  from?: Rect | XY;
  /** Where an arrow points. */
  to?: XY;
  /** A stroke's line, [x, y] pairs. */
  points?: [number, number][];
  /** The pen a stroke was drawn with (absent: the default). */
  pen?: Pen;
  comment?: string;
  label?: string;
  parent?: { state: "child" | "unconfirmed"; n: number | null };
  /** The page holding an image the person attached ("like this"). */
  reference?: string;
};

export type Region = { rect: Rect; label: string };

export type Clip = { name: string; frames: Rect[]; delaysMs: number[] };

export type Page = {
  id: string;
  title: string;
  size: { w: number; h: number };
  pixelRatio: number;
  notes: Note[];
  regions: Region[];
  hasFeedback: boolean;
  /** Taken out of the review by the person; the screenshot stays in the project. */
  removed: boolean;
  /** The decision this page is an option of: the person picks one option of each. */
  choice: string | null;
  /** The option of `choice` this page shows when an option spans pages; else the page is one by itself. */
  option: string | null;
  /** The person picked this page's option. */
  chosen: boolean;
  /** The person brought this screenshot into the review (pasted, dropped or picked a file). */
  addedByReviewer: boolean;
  look: string;
  /** Sprite sheet or GIF: where each frame is, clip by clip. */
  animation: { clips: Clip[] } | null;
  /** The web page it was taken from (http, https or file URL), if any. */
  url: string | null;
  /** The screenshot of the round before, with the notes made on it. */
  previous: { size: { w: number; h: number }; notes: Note[]; createdAt: string } | null;
};

export type Session = {
  id: string;
  status: "open" | "submitted" | "cancelled" | "expired";
  waited: boolean;
  output: string;
} | null;

export type Project = {
  dir: string;
  title: string;
  revision: number;
  reviewNotes: { id: string; comment: string }[];
  pages: Page[];
  session: Session;
  canUndo: boolean;
  canRedo: boolean;
};

export type Smart =
  | { state: "starting" | "ready" }
  | { state: "downloading"; done: number; total: number }
  | { state: "unavailable"; reason: string };

export type ApiError = {
  code: string;
  message: string;
  issues?: { reason: string; pageId: string | null; noteId: string | null }[];
  project?: Project;
};

export type Pen = { color: string; size: "thin" | "medium" | "thick" };

export type NewNote =
  | { kind: "point"; at: XY }
  /** `picked`: the window found the region for the person (smart select's object, or a box snapped to its content). */
  | { kind: "rect"; rect: Rect; picked?: "object" | "snapped" }
  | { kind: "arrow"; from: XY; to: XY }
  | { kind: "stroke"; points: XY[]; pen?: Pen }
  | { kind: "page" }
  | { kind: "review" };

type Edit = { project: Project; result?: { note?: Note; page?: { id: string } }; reloaded?: boolean };

export type UpdateStatus = {
  version: string;
  latest: string | null;
  outdated: boolean;
  install: { kind: "installer" | "portable" | "scoop" | "cargo" | "source" | "unknown"; dir: string };
  /** How to update by hand. */
  updateWith: string;
};

export const api = {
  updateStatus: () => invoke<UpdateStatus>("update_status"),
  /** False: this copy updates by hand (`updateWith`). */
  updateNow: (version: string) => invoke<boolean>("update_now", { version }),
  launchPath: () => invoke<string | null>("launch_path"),
  open: (path: string) => invoke<Project>("open_project", { path }),
  poll: () => invoke<{ reloaded: boolean; project: Project; smart: Smart }>("poll"),
  addNote: (page: string | null, note: NewNote, comment: string, ownership?: "child" | "standalone") =>
    invoke<Edit>("add_note", { page, note, comment, ownership: ownership ?? null }),
  placeNote: (page: string, id: string, note: NewNote, ownership?: "child" | "standalone") =>
    invoke<Edit>("place_note", { page, id, note, ownership: ownership ?? null }),
  /** An image file as a page; with forNote, as that note's reference image. */
  addPageFile: (path: string, after: string | null, forNote?: { page: string; note: string }) =>
    invoke<Edit>("add_page_file", { path, after, notePage: forNote?.page ?? null, note: forNote?.note ?? null }),
  addPageBytes: (bytes: Uint8Array, after: string | null, forNote?: { page: string; note: string }) =>
    invoke<Edit>("add_page_bytes", bytes, {
      headers: { ...(after ? { after } : {}), ...(forNote ? { "note-page": forNote.page, note: forNote.note } : {}) },
    }),
  detachImage: (page: string, id: string) => invoke<Edit>("detach_image", { page, id }),
  editNote: (page: string | null, id: string, comment: string) => invoke<Edit>("edit_note", { page, id, comment }),
  removeNote: (page: string | null, id: string) => invoke<Edit>("remove_note", { page, id }),
  setPageRemoved: (page: string, removed: boolean) => invoke<Edit>("set_page_removed", { page, removed }),
  hideArea: (page: string, rect: Rect) => invoke<Edit>("hide_area", { page, rect }),
  movePage: (page: string, before: string | null) => invoke<Edit>("move_page", { page, before }),
  renamePage: (page: string, title: string) => invoke<Edit>("rename_page", { page, title }),
  chooseOption: (page: string, chosen: boolean) => invoke<Edit>("choose_option", { page, chosen }),
  moveBlock: (page: string, from: Rect, to: Rect) => invoke<Edit>("move_block", { page, from, to, comment: null }),
  objectsAt: (page: string, x: number, y: number) => invoke<{ rects: Rect[]; best: number } | null>("objects_at", { page, x, y }),
  preparePage: (page: string) => invoke<void>("prepare_page", { page }),
  snapRect: (page: string, rect: Rect) => invoke<Rect | null>("snap_rect", { page, rect }),
  undo: () => invoke<Edit>("undo"),
  redo: () => invoke<Edit>("redo"),
  finish: () => invoke<{ output: string; project: Project }>("finish"),
  cancel: () => invoke<Edit>("cancel"),
  openUrl: (url: string) => invoke("open_url", { url }),
};

/** URL of a page image as it looks now (moves applied). */
export function pageUrl(page: Page): string {
  const windows = navigator.userAgent.includes("Windows");
  const base = windows ? "http://page.localhost/" : "page://localhost/";
  return `${base}${encodeURIComponent(page.id)}?v=${page.look}`;
}

/** The screenshot this page replaced (see `Page.previous`). */
export function previousUrl(page: Page): string {
  const windows = navigator.userAgent.includes("Windows");
  const base = windows ? "http://page.localhost/" : "page://localhost/";
  return `${base}${encodeURIComponent(page.id)}/previous?v=${encodeURIComponent(page.previous?.createdAt ?? "")}`;
}

export function asError(e: unknown): ApiError {
  if (e && typeof e === "object" && "code" in e) return e as ApiError;
  return { code: "unknown", message: String(e) };
}
