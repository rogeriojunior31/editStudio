import { RotateCcw, X } from "lucide-react";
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
};

export function PagesPanel({ pages, current, onPick, onRemove, onRestore }: Props) {
  const kept = pages.filter((p) => !p.removed);
  const removed = pages.filter((p) => p.removed);
  return (
    <aside className="panel pages">
      <div className="panel-head">
        {t("pages.title")}
        <span className="count">{kept.length}</span>
      </div>
      <div className="panel-body">
        {kept.map((p, i) => (
          <div key={p.id} className="page-row">
            <button className="page-item" aria-current={p.id === current} onClick={() => onPick(p.id)} title={`${p.title} (${i + 1})`}>
              <img className="page-thumb" src={pageUrl(p)} alt="" loading="lazy" draggable={false} />
              <div className="page-meta">
                <span className="page-name">{p.title}</span>
                {p.notes.length > 0 && <span className="badge">{p.notes.length}</span>}
              </div>
            </button>
            {kept.length > 1 && (
              <button
                className="icon-btn page-remove"
                title={t("pages.remove")}
                aria-label={`${t("pages.remove")}: ${p.title}`}
                onClick={() => onRemove(p.id)}
              >
                <X />
              </button>
            )}
          </div>
        ))}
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
