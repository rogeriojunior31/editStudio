import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowUpCircle, BoxSelect, EyeOff, ExternalLink, Globe, MoveUpRight, PenLine, Search as CommandIcon, Maximize, MousePointer2, Move, Redo2, Send, SquareDashedMousePointer, Undo2, CheckCircle2, FolderOpen } from "lucide-react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { api, asError, type ApiError, type NewNote, type Project, type Rect, type Pen, type Smart, type UpdateStatus, type XY } from "./api";
import { Canvas, type Compare, type Tool } from "./Canvas";
import { CommandPalette, type Command } from "./CommandPalette";
import { WindowControls } from "./WindowControls";
import { NotesPanel } from "./NotesPanel";
import { PagesPanel } from "./PagesPanel";
import { ChoiceBar, OptionsCompare, optionsOf } from "./Choices";
import { t, type Key } from "./i18n";

const POLL_MS = 1500;
const IMAGE_EXTENSIONS = ["png", "jpg", "jpeg", "webp", "bmp", "gif"];
const isImage = (path: string) => IMAGE_EXTENSIONS.includes(path.split(".").pop()?.toLowerCase() ?? "");

function Mark() {
  return (
    <svg className="brand-mark" viewBox="0 0 18 18" aria-hidden>
      <rect width="18" height="18" rx="4.5" fill="#1b1c20" />
      <path d="M9 3.2a4.6 4.6 0 0 1 4.6 4.6c0 3.1-4.6 7-4.6 7s-4.6-3.9-4.6-7A4.6 4.6 0 0 1 9 3.2Z" fill="#7c6cff" />
      <circle cx="9" cy="7.8" r="1.7" fill="#fff" />
    </svg>
  );
}

const TOOLS: { id: Tool; icon: typeof MousePointer2; label: Key; key: string }[] = [
  { id: "region", icon: SquareDashedMousePointer, label: "tool.region", key: "V" },
  { id: "point", icon: MousePointer2, label: "tool.point", key: "P" },
  { id: "box", icon: BoxSelect, label: "tool.box", key: "B" },
  { id: "arrow", icon: MoveUpRight, label: "tool.arrow", key: "A" },
  { id: "draw", icon: PenLine, label: "tool.draw", key: "D" },
  { id: "hide", icon: EyeOff, label: "tool.hide", key: "H" },
  { id: "move", icon: Move, label: "tool.move", key: "M" },
];

function sessionState(p: Project): { state: string; label: Key } {
  const s = p.session;
  if (!s) return { state: "none", label: "session.none" };
  if (s.status === "open") return s.waited ? { state: "waiting", label: "session.waiting" } : { state: "gone", label: "session.gone" };
  if (s.status === "submitted") return { state: "submitted", label: "session.submitted" };
  if (s.status === "cancelled") return { state: "none", label: "session.cancelled" };
  return { state: "none", label: "session.expired" };
}

function Welcome({ onOpen, error, loading }: { onOpen(): void; error: string | null; loading: boolean }) {
  return (
    <div className="center">
      <div className="titlebar-only" data-tauri-drag-region>
        <WindowControls />
      </div>
      <div className="welcome">
        <svg width="44" height="44" viewBox="0 0 18 18" aria-hidden>
          <rect width="18" height="18" rx="4.5" fill="#1b1c20" />
          <path d="M9 3.2a4.6 4.6 0 0 1 4.6 4.6c0 3.1-4.6 7-4.6 7s-4.6-3.9-4.6-7A4.6 4.6 0 0 1 9 3.2Z" fill="#7c6cff" />
          <circle cx="9" cy="7.8" r="1.7" fill="#fff" />
        </svg>
        <h1>{loading ? t("app.loading") : t("app.open")}</h1>
        <p>{t("app.openHint")}</p>
        <button className="btn btn-primary" onClick={onOpen} disabled={loading}>
          <FolderOpen size={15} /> {t("app.open")}
        </button>
        {error && (
          <div className="error">
            {t("app.openFailed")}: {error}
          </div>
        )}
      </div>
    </div>
  );
}

/** Where the page was taken from: host and path, opening the live page on click. */
function PageUrl({ url }: { url: string }) {
  let shown = url;
  try {
    const u = new URL(url);
    shown = u.protocol === "file:" ? decodeURIComponent(u.pathname.split("/").pop() ?? url) : u.host + (u.pathname === "/" ? "" : u.pathname);
  } catch {
    /* not a URL the browser understands: show it as it is */
  }
  const web = /^https?:\/\//i.test(url);
  if (!web) {
    return (
      <span className="page-url" title={url}>
        <Globe />
        <span className="page-url-text">{shown}</span>
      </span>
    );
  }
  return (
    <button
      className="page-url"
      title={`${t("page.openUrl")}: ${url}`}
      tabIndex={-1}
      onMouseDown={(e) => e.preventDefault()}
      onClick={() => void api.openUrl(url).catch(() => undefined)}
    >
      <Globe />
      <span className="page-url-text">{shown}</span>
      <ExternalLink className="page-url-open" />
    </button>
  );
}

export function App() {
  const [project, setProject] = useState<Project | null>(null);
  const [pageId, setPageId] = useState<string | null>(null);
  const [tool, setTool] = useState<Tool>("region");
  const [compare, setCompare] = useState<Compare>("off");
  const [selected, setSelected] = useState<string | null>(null);
  const [issues, setIssues] = useState<ApiError["issues"]>();
  const [toast, setToast] = useState<string | null>(null);
  const [openError, setOpenError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [sent, setSent] = useState(false);
  const [sending, setSending] = useState(false);
  const [pointer, setPointer] = useState<XY | null>(null);
  const [zoom, setZoom] = useState(100);
  const [fitSignal, setFitSignal] = useState(0);
  // The draw tool's pen, kept between reviews.
  const [pen, setPenState] = useState<Pen>(() => {
    try {
      const saved = JSON.parse(localStorage.getItem("pen") ?? "null");
      if (saved && /^#[0-9a-f]{6}$/.test(saved.color) && ["thin", "medium", "thick"].includes(saved.size)) return saved;
    } catch {
      /* the default */
    }
    return { color: "#e5484d", size: "medium" };
  });
  const setPen = useCallback((p: Pen) => {
    setPenState(p);
    localStorage.setItem("pen", JSON.stringify(p));
  }, []);
  const [zoomSignal, setZoomSignal] = useState<{ step: "in" | "out" | "actual"; n: number } | null>(null);
  const zoomTo = useCallback((step: "in" | "out" | "actual") => setZoomSignal((z) => ({ step, n: (z?.n ?? 0) + 1 })), []);
  const [smart, setSmart] = useState<Smart>({ state: "starting" });
  const [palette, setPalette] = useState(false);
  /** A page whose choice's options are shown side by side. */
  const [comparing, setComparing] = useState<string | null>(null);
  const toastTimer = useRef<number>(undefined);

  const flash = useCallback((text: string) => {
    setToast(text);
    window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), 2600);
  }, []);

  const show = useCallback((p: Project) => {
    setProject(p);
    // Stay on the page shown while it is in the review; else the nearest one still in it.
    setPageId((id) => {
      const at = p.pages.findIndex((x) => x.id === id);
      if (at >= 0 && !p.pages[at].removed) return id;
      const after = p.pages.slice(Math.max(at, 0)).find((x) => !x.removed);
      return (after ?? [...p.pages].reverse().find((x) => !x.removed) ?? p.pages[0])?.id ?? null;
    });
  }, []);

  const openPath = useCallback(
    async (path: string) => {
      setLoading(true);
      setOpenError(null);
      try {
        show(await api.open(path));
      } catch (e) {
        setOpenError(asError(e).message);
      }
      setLoading(false);
    },
    [show],
  );

  useEffect(() => {
    api.launchPath().then((p) => (p ? openPath(p) : setLoading(false)));
  }, [openPath]);

  // A newer editStudio: offered in the status bar, installed once the window closes.
  const [update, setUpdate] = useState<UpdateStatus | null>(null);
  const [updateQueued, setUpdateQueued] = useState(false);
  useEffect(() => {
    api.updateStatus().then((u) => u.outdated && setUpdate(u), () => {});
  }, []);
  const startUpdate = useCallback(() => {
    if (!update?.latest) return;
    const manual = () =>
      navigator.clipboard.writeText(update.updateWith).then(
        () => flash(t("update.copied")),
        () => flash(update.updateWith),
      );
    if (update.install.kind === "source" || update.install.kind === "unknown") return void manual();
    api.updateNow(update.latest).then(
      (started) => {
        if (!started) return void manual();
        setUpdateQueued(true);
        flash(t("update.started", { v: update.latest! }));
      },
      (e) => flash(t("update.failed", { e: asError(e).message })),
    );
  }, [update, flash]);

  // Follow the agent: new pages or notes it saved, and whether it still waits.
  useEffect(() => {
    if (!project) return;
    const id = window.setInterval(async () => {
      try {
        const r = await api.poll();
        setProject((cur) => (cur && JSON.stringify(cur) === JSON.stringify(r.project) ? cur : r.project));
        if (r.reloaded) flash(t("status.reloaded"));
        setSmart((cur) => (JSON.stringify(cur) === JSON.stringify(r.smart) ? cur : r.smart));
      } catch {
        /* folder briefly unavailable; next poll retries */
      }
    }, POLL_MS);
    return () => window.clearInterval(id);
  }, [project !== null, flash]); // eslint-disable-line react-hooks/exhaustive-deps

  // A new round opened on this project (the agent reuses this window): leave
  // the "sent" screen and come forward so the person sees it.
  const roundId = project?.session?.status === "open" ? project.session.id : null;
  const lastRound = useRef<string | undefined>(undefined); // undefined: no project seen yet
  const loaded = project !== null;
  useEffect(() => {
    if (!loaded) return;
    const before = lastRound.current;
    lastRound.current = roundId ?? "";
    if (before === undefined || !roundId || before === roundId) return;
    setSent(false);
    const win = getCurrentWindow();
    win.unminimize().then(() => win.setFocus()).catch(() => undefined);
    flash(t("status.newRound"));
  }, [roundId, loaded, flash]);

  const page = project?.pages.find((p) => p.id === pageId) ?? null;

  // Prepare pages for smart select once the model is ready (and after moves): the one
  // on screen first, then the others, so switching pages is instant.
  const looks = project?.pages.map((p) => `${p.id}:${p.look}`).join(",");
  useEffect(() => {
    if (!project || !page || smart.state !== "ready") return;
    let stopped = false;
    (async () => {
      for (const id of [page.id, ...project.pages.map((p) => p.id).filter((id) => id !== page.id)]) {
        if (stopped) return;
        await api.preparePage(id).catch(() => undefined);
      }
    })();
    return () => {
      stopped = true;
    };
  }, [page?.id, looks, smart.state]); // eslint-disable-line react-hooks/exhaustive-deps

  async function run(call: Promise<{ project: Project; reloaded?: boolean }>): Promise<ApiError | null> {
    try {
      const r = await call;
      show(r.project);
      if ("reloaded" in r && r.reloaded) flash(t("status.reloaded"));
      setIssues((i) => (i ? [] : i));
      return null;
    } catch (e) {
      const err = asError(e);
      if (err.code !== "parent_unconfirmed") flash(err.message);
      return err;
    }
  }

  const addNote = (note: NewNote, comment: string, ownership?: "child" | "standalone") =>
    run(api.addNote(page?.id ?? null, note, comment, ownership));
  const placeNote = (id: string, note: NewNote, ownership?: "child" | "standalone") => run(api.placeNote(page!.id, id, note, ownership));
  const moveBlock = (from: Rect, to: Rect) => run(api.moveBlock(page!.id, from, to));
  const snapRect = (rect: Rect) => api.snapRect(page!.id, rect).catch(() => null);

  // Screenshots the person brings in become pages after the one shown, and open.
  const pageRef = useRef(page);
  pageRef.current = page;
  /** Adds a page; gives its id, so the next one can go after it. An image
   *  attached to note n stays in the background: the person keeps working there. */
  async function bring(call: () => Promise<{ project: Project; result?: { page?: { id: string } } }>, forNote?: number): Promise<string | null> {
    try {
      const r = await call();
      show(r.project);
      const id = r.result?.page?.id;
      if (id && forNote !== undefined) flash(t("notes.attached", { n: forNote }));
      else if (id) {
        setPageId(id);
        setSelected(null);
        flash(t("pages.added", { page: r.project.pages.find((p) => p.id === id)?.title ?? id }));
      }
      return id ?? null;
    } catch (e) {
      flash(asError(e).message);
      return null;
    }
  }
  async function bringFiles(paths: string[]) {
    // One after another, each after the one added before it, so they keep their order.
    let after = pageRef.current?.id ?? null;
    for (const path of paths) after = (await bring(() => api.addPageFile(path, after))) ?? after;
  }
  const selectedRef = useRef(selected);
  selectedRef.current = selected;
  /** The note selected on the page shown, which a pasted image is attached to. */
  const attachTarget = () => {
    const p = pageRef.current;
    const n = p?.notes.find((x) => x.id === selectedRef.current);
    return p && n ? { page: p.id, note: n.id, n: n.n } : null;
  };
  async function attachImage(noteId: string) {
    const n = page?.notes.find((x) => x.id === noteId);
    if (!page || !n) return;
    const picked = await openDialog({ multiple: false, title: t("notes.attach"), filters: [{ name: "Images", extensions: IMAGE_EXTENSIONS }] });
    if (typeof picked === "string") await bring(() => api.addPageFile(picked, null, { page: page.id, note: noteId }), n.n);
  }
  async function pickImages() {
    const picked = await openDialog({ multiple: true, title: t("pages.add"), filters: [{ name: "Images", extensions: IMAGE_EXTENSIONS }] });
    if (picked) await bringFiles(Array.isArray(picked) ? picked : [picked]);
  }

  // Ctrl+V with an image on the clipboard (outside a text box) adds it as a page.
  useEffect(() => {
    if (!project) return;
    const paste = (e: ClipboardEvent) => {
      if (e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement) return;
      const file = Array.from(e.clipboardData?.items ?? []).find((i) => i.kind === "file" && i.type.startsWith("image/"))?.getAsFile();
      if (!file) return;
      e.preventDefault();
      // With a note selected the image is what that note means ("like this"); else a page.
      const to = attachTarget();
      void file.arrayBuffer().then((b) =>
        bring(() => api.addPageBytes(new Uint8Array(b), pageRef.current?.id ?? null, to ?? undefined), to?.n),
      );
    };
    window.addEventListener("paste", paste);
    return () => window.removeEventListener("paste", paste);
  }, [!!project]); // eslint-disable-line react-hooks/exhaustive-deps

  // Image files dropped on the window.
  const [dropping, setDropping] = useState(false);
  useEffect(() => {
    if (!project) return;
    const off = getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === "enter") setDropping(p.paths.some(isImage));
      else if (p.type === "leave") setDropping(false);
      else if (p.type === "drop") {
        setDropping(false);
        const images = p.paths.filter(isImage);
        if (images.length) void bringFiles(images);
      }
    });
    return () => void off.then((f) => f());
  }, [!!project]); // eslint-disable-line react-hooks/exhaustive-deps

  async function finish() {
    if (sending) return;
    setSending(true);
    try {
      const r = await api.finish();
      show(r.project);
      setIssues(undefined);
      setSent(true);
    } catch (e) {
      const err = asError(e);
      if (err.project) show(err.project);
      if (err.code === "not_exportable" && err.issues) setIssues(err.issues);
      else flash(err.code === "no_open_session" ? t("finish.noSession") : err.message);
    }
    setSending(false);
  }

  async function cancel() {
    if (!window.confirm(t("action.cancelConfirm"))) return;
    await run(api.cancel());
  }

  async function choose(id: string, chosen: boolean) {
    const p = project?.pages.find((x) => x.id === id);
    if (!(await run(api.chooseOption(id, chosen))) && chosen && p) flash(t("choice.chosenToast", { page: p.option ?? p.title, choice: p.choice ?? "" }));
  }

  async function pickFolder() {
    const dir = await openDialog({ directory: true, title: t("app.open") });
    if (typeof dir === "string") openPath(dir);
  }

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement) return;
      const mod = e.ctrlKey || e.metaKey;
      if (mod && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPalette((p) => !p);
      } else if (mod && e.key.toLowerCase() === "z") {
        e.preventDefault();
        run(e.shiftKey ? api.redo() : api.undo());
      } else if (mod && e.key.toLowerCase() === "y") {
        e.preventDefault();
        run(api.redo());
      } else if (mod && e.key === "Enter") {
        e.preventDefault();
        finish();
      } else if (mod && e.key === "0") {
        e.preventDefault();
        setFitSignal((n) => n + 1);
      } else if (mod && (e.key === "=" || e.key === "+")) {
        e.preventDefault();
        zoomTo("in");
      } else if (mod && e.key === "-") {
        e.preventDefault();
        zoomTo("out");
      } else if (mod && e.key === "1") {
        e.preventDefault();
        zoomTo("actual");
      } else if (!mod && !e.altKey) {
        const tl = TOOLS.find((x) => x.key.toLowerCase() === e.key.toLowerCase());
        if (tl) setTool(tl.id);
        // C steps through the comparison views, on pages that have a previous round.
        if (e.key.toLowerCase() === "c" && page?.previous) setCompare((c) => (c === "off" ? "side" : c === "side" ? "slider" : "off"));
        if ((e.key === "Delete" || e.key === "Backspace") && selected && page) {
          run(api.removeNote(page.id, selected));
          setSelected(null);
        }
        if (project && (e.key === "PageDown" || e.key === "PageUp")) {
          const kept = project.pages.filter((p) => !p.removed);
          const i = kept.findIndex((p) => p.id === pageId);
          const next = kept[i + (e.key === "PageDown" ? 1 : -1)];
          if (next) setPageId(next.id);
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  if (!project || !page) return <Welcome onOpen={pickFolder} error={openError} loading={loading} />;

  const session = sessionState(project);
  const options = optionsOf(project.pages, page);
  const compared = comparing ? project.pages.find((p) => p.id === comparing && !p.removed) : undefined;
  const comparedOptions = compared ? optionsOf(project.pages, compared) : [];
  const canFinish = project.session?.status === "open";

  const commands: Command[] = [
    ...TOOLS.map((x) => ({ id: `tool-${x.id}`, label: t(x.label), hint: x.key, run: () => setTool(x.id) })),
    ...(page.previous
      ? (["side", "slider", "off"] as const).map((c) => ({
          id: `compare-${c}`,
          label: `${t("compare.title").replace(/ \(C\)$/, "")}: ${t(`compare.${c}`)}`,
          hint: "C",
          run: () => setCompare(c),
        }))
      : []),
    ...(options.length > 1
      ? [
          { id: "choice-compare", label: `${t("choice.compare")}: ${page.choice}`, run: () => setComparing(page.id) },
          { id: "choice-choose", label: `${t("choice.choose")}: ${page.title}`, run: () => choose(page.id, true) },
        ]
      : []),
    ...(canFinish
      ? [
          { id: "finish", label: t("action.finish"), hint: "Ctrl+Enter", run: finish },
          { id: "cancel", label: t("action.cancel"), run: cancel },
        ]
      : []),
    { id: "undo", label: t("action.undo"), hint: "Ctrl+Z", run: () => run(api.undo()) },
    { id: "redo", label: t("action.redo"), hint: "Ctrl+Y", run: () => run(api.redo()) },
    { id: "fit", label: t("action.fit"), hint: "Ctrl+0", run: () => setFitSignal((n) => n + 1) },
    { id: "zoom-in", label: t("action.zoomIn"), hint: "Ctrl++", run: () => zoomTo("in") },
    { id: "zoom-out", label: t("action.zoomOut"), hint: "Ctrl+-", run: () => zoomTo("out") },
    { id: "zoom-actual", label: t("action.actualSize"), hint: "Ctrl+1", run: () => zoomTo("actual") },
    ...project.pages.filter((p) => !p.removed).map((p) => ({
      id: `page-${p.id}`,
      label: t("palette.goTo", { page: p.title }),
      run: () => {
        setPageId(p.id);
        setSelected(null);
      },
    })),
  ];

  return (
    <div className="app">
      <header className="topbar" data-tauri-drag-region>
        <div className="brand" data-tauri-drag-region>
          <Mark />
          <span className="brand-title" data-tauri-drag-region>{project.title}</span>
          <span className="brand-sep" data-tauri-drag-region>/</span>
          <span className="brand-page" data-tauri-drag-region>{page.title}</span>
          {page.url && <PageUrl url={page.url} />}
        </div>

        <div className="tools" role="toolbar">
          {TOOLS.map(({ id, icon: Icon, label, key }) => (
            <button key={id} className="tool" aria-pressed={tool === id} title={`${t(label)} (${key})`} onClick={() => setTool(id)}>
              <Icon />
              <span className="tool-label">{t(label)}</span>
            </button>
          ))}
        </div>

        <div className="top-actions" data-tauri-drag-region>
          <button className="icon-btn" title={`${t("palette.open")} (Ctrl+K)`} onClick={() => setPalette(true)}>
            <CommandIcon />
          </button>
          <button className="icon-btn" title={`${t("action.undo")} (Ctrl+Z)`} disabled={!project.canUndo} onClick={() => run(api.undo())}>
            <Undo2 />
          </button>
          <button className="icon-btn" title={`${t("action.redo")} (Ctrl+Y)`} disabled={!project.canRedo} onClick={() => run(api.redo())}>
            <Redo2 />
          </button>
          <span className="divider" />
          <span className="session" data-state={session.state} title={session.state === "gone" ? t("session.goneHint") : undefined}>
            <span className="session-dot" />
            {t(session.label)}
          </span>
          <button className="btn btn-ghost" disabled={!canFinish} onClick={cancel}>
            {t("action.cancel")}
          </button>
          <button className="btn btn-primary" disabled={!canFinish || sending} onClick={finish} title="Ctrl+Enter">
            <Send size={14} /> {sending ? t("action.sending") : t("action.finish")}
          </button>
        </div>
        <WindowControls />
      </header>

      <PagesPanel
        pages={project.pages}
        current={page.id}
        onPick={(id) => { setPageId(id); setSelected(null); }}
        onRemove={async (id) => {
          const title = project.pages.find((p) => p.id === id)?.title ?? id;
          setSelected(null);
          if (!(await run(api.setPageRemoved(id, true)))) flash(t("pages.removedToast", { page: title }));
        }}
        onRestore={(id) => run(api.setPageRemoved(id, false))}
        onCompare={setComparing}
        onAdd={pickImages}
        onMove={(id, before) => run(api.movePage(id, before))}
        onRename={(id, title) => run(api.renamePage(id, title))}
      />

      {page.choice && (
        <ChoiceBar
          page={page}
          options={options}
          raised={!!page.previous}
          onPick={(id) => { setPageId(id); setSelected(null); }}
          onChoose={choose}
          onCompare={() => setComparing(page.id)}
        />
      )}

      {dropping && (
        <div className="drop-overlay" aria-hidden>
          <span>{t("pages.drop")}</span>
        </div>
      )}

      <Canvas
        page={page}
        tool={tool}
        compare={compare}
        onCompare={setCompare}
        selectedId={selected}
        fitSignal={fitSignal}
        zoomSignal={zoomSignal}
        pen={pen}
        onPen={setPen}
        onSelect={setSelected}
        addNote={addNote}
        placeNote={placeNote}
        moveBlock={moveBlock}
        snapRect={snapRect}
        referenceOf={(id) => project.pages.find((p) => p.id === id && !p.removed) ?? null}
        hideArea={async (rect) => {
          if (!(await run(api.hideArea(page.id, rect)))) flash(t("tool.hidden"));
        }}
        smartReady={smart.state === "ready"}
        topInset={page.choice ? 56 : 0}
        onPointer={setPointer}
        onZoom={setZoom}
      />

      <NotesPanel
        project={project}
        page={page}
        selectedId={selected}
        issues={issues}
        onSelect={setSelected}
        onGoTo={(p, n) => {
          setPageId(p);
          setSelected(n);
        }}
        onEdit={(id, comment, onPage) => run(api.editNote(onPage ? page.id : null, id, comment))}
        onAttach={attachImage}
        onDetach={(id) => run(api.detachImage(page.id, id))}
        onDelete={(id, onPage) => {
          run(api.removeNote(onPage ? page.id : null, id));
          if (id === selected) setSelected(null);
        }}
        onAdd={(kind, comment) => run(api.addNote(kind === "page" ? page.id : null, { kind }, comment))}
      />

      <footer className="statusbar">
        <span>
          <span className="num">{page.size.w}×{page.size.h}</span> px
          {page.pixelRatio !== 1 && <> · @<span className="num">{page.pixelRatio}</span>x</>}
        </span>
        <span>{pointer ? <span className="num">{pointer.x}, {pointer.y}</span> : "—"}</span>
        <span title={smart.state === "unavailable" ? smart.reason : undefined}>
          {smart.state === "downloading"
            ? t("smart.downloading", { p: Math.floor((smart.done / smart.total) * 100) })
            : t(`smart.${smart.state}` as Key)}
        </span>
        <span className="spacer" />
        {update?.latest && (
          <button
            className="update-chip"
            disabled={updateQueued}
            title={
              update.install.kind === "source" || update.install.kind === "unknown"
                ? t("update.titleManual", { v: update.latest, c: update.updateWith })
                : t("update.title", { v: update.latest })
            }
            onClick={startUpdate}
          >
            <ArrowUpCircle size={12} />
            {updateQueued ? t("update.queued") : t("update.available", { v: update.latest })}
          </button>
        )}
        <span>
          <kbd>Ctrl</kbd> + wheel or <kbd>Ctrl</kbd> <kbd>+</kbd>/<kbd>-</kbd> zoom · <kbd>Space</kbd> drag to pan
        </span>
        <button className="icon-btn" style={{ width: 20, height: 20 }} title={`${t("action.fit")} (Ctrl+0)`} onClick={() => setFitSignal((n) => n + 1)}>
          <Maximize size={12} />
        </button>
        <button
          className="zoom-btn num"
          title={zoom === 100 ? `${t("action.fit")} (Ctrl+0)` : `${t("action.actualSize")} (Ctrl+1)`}
          onClick={() => (zoom === 100 ? setFitSignal((n) => n + 1) : zoomTo("actual"))}
        >
          {t("status.zoom", { z: zoom })}
        </button>
      </footer>

      {toast && <div className="toast">{toast}</div>}

      {comparedOptions.length > 0 && (
        <OptionsCompare
          options={comparedOptions}
          onChoose={(id) => choose(id, true)}
          onOpen={(id) => {
            setPageId(id);
            setSelected(null);
            setComparing(null);
          }}
          onClose={() => setComparing(null)}
        />
      )}

      {palette && <CommandPalette commands={commands} onClose={() => setPalette(false)} />}

      {sent && (
        <div className="sent">
          <div className="sent-card">
            <CheckCircle2 size={32} color="var(--ok)" />
            <h2>{t("finish.sent")}</h2>
            <button className="btn btn-primary" onClick={() => getCurrentWindow().close().catch(() => setSent(false))}>
              {t("finish.close")}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
