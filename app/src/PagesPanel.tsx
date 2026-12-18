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

export function PagesPanel({ pages, current, onPick, onRemove, onRestore, onCompare, onAdd }: Props) {
  const kept = pages.filter((p) => !p.removed);
  const removed = pages.filter((p) => p.removed);
  const row = (p: Page) => (
    <div key={p.id} className="page-row">
      <button className="page-item" aria-current={p.id === current} onClick={() => onPick(p.id)} title={`${p.title} (${kept.indexOf(p) + 1})`}>
        <span className="page-thumb">
          <img src={pageUrl(p)} alt="" loading="lazy" draggable={false} />
        </span>
        <div className="page-meta">
          <span className="page-name">{p.title}</span>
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
      <div className="panel-body">
        {entries(kept).map((e) =>
          "page" in e ? (
            row(e.page)
          ) : (
            <div key={`choice:${e.choice}`} className="page-choice" data-chosen={e.options.some((p) => p.chosen)}>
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
                  {row(p)}
                </div>
              ))}
            </div>
          ),
        )}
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
