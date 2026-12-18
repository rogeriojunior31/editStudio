import { useRef, useState } from "react";
import { Check, ImagePlus, LayoutGrid, RotateCcw, X } from "lucide-react";
import type { Page } from "./api";
import { pageUrl } from "./api";
import { t } from "./i18n";

type Props = {
  pages: Page[];
  current: string;
  onPick(id: string): void;
  /** Take the page out of the review (it stays in the project). */
  onRemove(id: string): void;
  onRestore(id: string): void;
  /** Show every option of the choice side by side. */
  onCompare(id: string): void;
  /** Pick image files to add as pages. */
  onAdd(): void;
  /** Put the page before another, or last (null). */
  onMove(id: string, before: string | null): void;
  onRename(id: string, title: string): void;
};

/** Pages in order, the options of a choice together where its first option is. */
type Entry = { page: Page } | { choice: string; options: Page[] };

function entries(pages: Page[]): Entry[] {
  const out: Entry[] = [];
  for (const page of pages) {
    if (!page.choice) {
      out.push({ page });
      continue;
    }
    const group = out.find((e): e is Extract<Entry, { choice: string }> => "choice" in e && e.choice === page.choice);
    if (group) group.options.push(page);
    else out.push({ choice: page.choice, options: [page] });
  }
  return out;
}

/** The page an entry starts with: what another page is put before to go above it. */
const head = (e: Entry) => ("page" in e ? e.page.id : e.options[0].id);

export function PagesPanel({ pages, current, onPick, onRemove, onRestore, onCompare, onAdd, onMove, onRename }: Props) {
  const kept = pages.filter((p) => !p.removed);
  const removed = pages.filter((p) => p.removed);
  const list = entries(kept);
  const heads = list.map(head);

  // Dragging a page (not an option of a choice: those stay together) to another place.
  const [drag, setDrag] = useState<{ id: string; y0: number; moved: boolean; before: string | null } | null>(null);
  const body = useRef<HTMLDivElement>(null);
  const dragged = useRef(false);
  const [renaming, setRenaming] = useState<string | null>(null);

  /** Where a page dropped at y goes: before the first entry whose middle is below y, or last. */
  function dropAt(y: number): string | null {
    for (const el of Array.from(body.current?.querySelectorAll<HTMLElement>("[data-entry]") ?? [])) {
      const r = el.getBoundingClientRect();
      if (y < r.top + r.height / 2) return el.dataset.entry!;
    }
    return null;
  }
  /** Whether putting id before `before` changes the order. */
  const changes = (id: string, before: string | null) => {
    const i = heads.indexOf(id);
    return before !== id && (before === null ? i !== heads.length - 1 : heads.indexOf(before) !== i + 1);
  };
  const move = (id: string, before: string | null) => {
    if (changes(id, before)) onMove(id, before);
  };

  const row = (p: Page, movable: boolean) => (
    <div key={p.id} className="page-row" data-dragging={(drag?.moved && drag.id === p.id) || undefined}>
      <button
        className="page-item"
        aria-current={p.id === current}
        onClick={() => {
          if (dragged.current) dragged.current = false;
          else onPick(p.id);
        }}
        title={`${p.title} (${kept.indexOf(p) + 1}) · ${t(movable ? "pages.orderHint" : "pages.renameHint")}`}
        onPointerDown={(e) => {
          if (!movable || e.button !== 0 || renaming) return;
          setDrag({ id: p.id, y0: e.clientY, moved: false, before: null });
        }}
        onPointerMove={(e) => {
          if (!drag || drag.id !== p.id) return;
          const moved = drag.moved || Math.abs(e.clientY - drag.y0) > 4;
          // Held only once it is a drag, so a double click still reaches the title.
          if (moved && !drag.moved) e.currentTarget.setPointerCapture(e.pointerId);
          if (moved) setDrag({ ...drag, moved, before: dropAt(e.clientY) });
        }}
        onPointerUp={() => {
          if (drag?.moved) {
            dragged.current = true;
            move(drag.id, drag.before);
          }
          setDrag(null);
        }}
        onPointerCancel={() => setDrag(null)}
        onKeyDown={(e) => {
          if (e.key === "F2") {
            e.preventDefault();
            setRenaming(p.id);
          }
          if (!movable || !e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
          e.preventDefault();
          const i = heads.indexOf(p.id);
          if (e.key === "ArrowUp" && i > 0) move(p.id, heads[i - 1]);
          if (e.key === "ArrowDown" && i < heads.length - 1) move(p.id, heads[i + 2] ?? null);
        }}
      >
        <span className="page-thumb">
          <img src={pageUrl(p)} alt="" loading="lazy" draggable={false} />
        </span>
        <div className="page-meta">
          {renaming === p.id ? (
            <Rename
              title={p.title}
              onDone={(title) => {
                setRenaming(null);
                if (title !== null && title.trim() && title.trim() !== p.title) onRename(p.id, title);
              }}
            />
          ) : (
            <span
              className="page-name"
              onDoubleClick={(e) => {
                e.stopPropagation();
                setRenaming(p.id);
              }}
            >
              {p.title}
            </span>
          )}
          {p.addedByReviewer && (
            <span className="badge badge-yours" title={t("pages.yoursHint")}>
              {t("pages.yours")}
            </span>
          )}
          {p.chosen && (
            <span className="badge badge-chosen">
              <Check size={11} /> {t("choice.chosen")}
            </span>
          )}
          {p.notes.length > 0 && <span className="badge">{p.notes.length}</span>}
        </div>
      </button>
      {kept.length > 1 && (
        <button className="icon-btn page-remove" title={t("pages.remove")} aria-label={`${t("pages.remove")}: ${p.title}`} onClick={() => onRemove(p.id)}>
          <X />
        </button>
      )}
    </div>
  );
  return (
    <aside className="panel pages">
      <div className="panel-head">
        {t("pages.title")}
        <span className="count">{kept.length}</span>
        <button className="icon-btn pages-add" title={t("pages.add")} aria-label={t("pages.add")} onClick={onAdd}>
          <ImagePlus />
        </button>
      </div>
      <div className="panel-body" ref={body} data-dragging={drag?.moved || undefined}>
        {list.map((e) => {
          const at = head(e);
          // The line where a dragged page would go.
          const mark = drag?.moved && drag.before === at && changes(drag.id, at) ? true : undefined;
          return "page" in e ? (
            <div key={at} data-entry={at} data-drop={mark}>
              {row(e.page, true)}
            </div>
          ) : (
            <div key={`choice:${e.choice}`} data-entry={at} data-drop={mark} className="page-choice" data-chosen={e.options.some((p) => p.chosen)}>
              <div className="page-choice-head">
                <span className="page-choice-name" title={e.choice}>
                  {e.options.some((p) => p.chosen) ? <Check size={12} /> : null}
                  {t("choice.pickOne")} · {e.choice}
                </span>
                {e.options.length > 1 && (
                  <button className="icon-btn" title={t("choice.compare")} aria-label={`${t("choice.compare")}: ${e.choice}`} onClick={() => onCompare(e.options[0].id)}>
                    <LayoutGrid />
                  </button>
                )}
              </div>
              {e.options.map((p, i) => (
                <div key={p.id}>
                  {/* An option spanning pages is named above its first page. */}
                  {p.option && p.option !== e.options[i - 1]?.option && <div className="page-option-name">{p.option}</div>}
                  {row(p, false)}
                </div>
              ))}
            </div>
          );
        })}
        {drag?.moved && drag.before === null && changes(drag.id, null) && <div className="page-drop-end" />}
        {removed.length > 0 && (
          <div className="pages-removed">
            <div className="pages-removed-head">
              {t("pages.removed")}
              <span className="count">{removed.length}</span>
            </div>
            {removed.map((p) => (
              <div key={p.id} className="page-removed">
                <span className="page-name" title={p.title}>
                  {p.title}
                </span>
                <button className="btn btn-ghost btn-small" aria-label={`${t("pages.restore")}: ${p.title}`} onClick={() => onRestore(p.id)}>
                  <RotateCcw size={13} /> {t("pages.restore")}
                </button>
              </div>
            ))}
          </div>
        )}
      </div>
    </aside>
  );
}

/** The title being edited: Enter or leaving keeps it, Esc puts the old one back. */
function Rename({ title, onDone }: { title: string; onDone(title: string | null): void }) {
  const [text, setText] = useState(title);
  const done = useRef(false);
  const finish = (value: string | null) => {
    if (done.current) return;
    done.current = true;
    onDone(value);
  };
  return (
    <input
      className="page-rename"
      autoFocus
      value={text}
      maxLength={200}
      aria-label={t("pages.rename")}
      onFocus={(e) => e.currentTarget.select()}
      onChange={(e) => setText(e.target.value)}
      onClick={(e) => e.stopPropagation()}
      onPointerDown={(e) => e.stopPropagation()}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") finish(text);
        if (e.key === "Escape") finish(null);
      }}
      onBlur={() => finish(text)}
    />
  );
}
