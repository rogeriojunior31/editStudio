import type { Page } from "./api";
import { pageUrl } from "./api";
import { t } from "./i18n";

export function PagesPanel({ pages, current, onPick }: { pages: Page[]; current: string; onPick(id: string): void }) {
  return (
    <aside className="panel pages">
      <div className="panel-head">
        {t("pages.title")}
        <span className="count">{pages.length}</span>
      </div>
      <div className="panel-body">
        {pages.map((p, i) => (
          <button key={p.id} className="page-item" aria-current={p.id === current} onClick={() => onPick(p.id)} title={`${p.title} (${i + 1})`}>
            <img className="page-thumb" src={pageUrl(p)} alt="" loading="lazy" draggable={false} />
            <div className="page-meta">
              <span className="page-name">{p.title}</span>
              {p.notes.length > 0 && <span className="badge">{p.notes.length}</span>}
            </div>
          </button>
        ))}
      </div>
    </aside>
  );
}
