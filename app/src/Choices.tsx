import { useEffect } from "react";
import { Check, ChevronLeft, ChevronRight, LayoutGrid, X } from "lucide-react";
import type { Page } from "./api";
import { pageUrl } from "./api";
import { t } from "./i18n";

/** One option of a choice: a page, or the pages showing the same design. */
export type ChoiceOption = { key: string; name: string | null; pages: Page[]; chosen: boolean };

/** The options of `page`'s choice still in the review, in page order. */
export function optionsOf(pages: Page[], page: Page): ChoiceOption[] {
  if (!page.choice) return [];
  const out: ChoiceOption[] = [];
  for (const p of pages) {
    if (p.removed || p.choice !== page.choice) continue;
    const key = p.option ?? p.id;
    const found = out.find((o) => o.key === key);
    if (found) {
      found.pages.push(p);
      found.chosen ||= p.chosen;
    } else out.push({ key, name: p.option, pages: [p], chosen: p.chosen });
  }
  return out;
}

const keyOf = (p: Page) => p.option ?? p.id;
const label = (o: ChoiceOption) => o.name ?? o.pages[0].title;

type BarProps = {
  page: Page;
  options: ChoiceOption[];
  raised: boolean;
  onPick(id: string): void;
  onChoose(id: string, chosen: boolean): void;
  onCompare(): void;
};

/** Over the canvas on an option: which decision, which option, and the way to pick it. */
export function ChoiceBar({ page, options, raised, onPick, onChoose, onCompare }: BarProps) {
  const i = options.findIndex((o) => o.key === keyOf(page));
  const at = options[i]?.pages.findIndex((p) => p.id === page.id) ?? 0;
  // The same page of the next option (home of one, home of the next), or its first.
  const step = (d: number) => {
    const next = options[(i + d + options.length) % options.length];
    return (next.pages[at] ?? next.pages[0]).id;
  };
  const named = options[i]?.name;
  return (
    <div className="choice-bar" data-raised={raised} onPointerDown={(e) => e.stopPropagation()}>
      <button className="icon-btn" title={t("choice.previous")} aria-label={t("choice.previous")} onClick={() => onPick(step(-1))}>
        <ChevronLeft />
      </button>
      <div className="choice-what">
        <span className="choice-name">{page.choice}</span>
        <span className="choice-of">
          {named ? t("choice.namedOption", { name: named, i: i + 1, n: options.length }) : t("choice.option", { i: i + 1, n: options.length })}
        </span>
      </div>
      <button className="icon-btn" title={t("choice.next")} aria-label={t("choice.next")} onClick={() => onPick(step(1))}>
        <ChevronRight />
      </button>
      <span className="divider" />
      <button className="btn btn-ghost btn-small" onClick={onCompare}>
        <LayoutGrid size={13} /> {t("choice.compare")}
      </button>
      <button className="btn btn-small choice-choose" aria-pressed={page.chosen} onClick={() => onChoose(page.id, !page.chosen)}>
        <Check size={13} /> {page.chosen ? t("choice.chosen") : t("choice.choose")}
      </button>
    </div>
  );
}

type CompareProps = {
  options: ChoiceOption[];
  onChoose(id: string): void;
  onOpen(id: string): void;
  onClose(): void;
};

/** Every option of a choice side by side, its pages one under another, to pick one. */
export function OptionsCompare({ options, onChoose, onOpen, onClose }: CompareProps) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
      const n = Number(e.key);
      if (n >= 1 && n <= options.length && !e.ctrlKey && !e.metaKey && !e.altKey) {
        e.stopPropagation();
        onChoose(options[n - 1].pages[0].id);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [options, onChoose, onClose]);

  const choice = options[0]?.pages[0].choice ?? "";
  return (
    <div className="options" role="dialog" aria-label={t("choice.compareTitle", { choice })}>
      <div className="options-head">
        <h2>{t("choice.compareTitle", { choice })}</h2>
        <span className="options-hint">{t("choice.compareHint", { n: options.length })}</span>
        <button className="icon-btn" title="Esc" aria-label="Close" onClick={onClose}>
          <X />
        </button>
      </div>
      <div className="options-grid" style={{ gridTemplateColumns: `repeat(${Math.min(options.length, 4)}, minmax(0, 1fr))` }}>
        {options.map((o, i) => {
          const notes = o.pages.reduce((n, p) => n + p.notes.length, 0);
          return (
            <section key={o.key} className="option" data-chosen={o.chosen}>
              <header className="option-head">
                <kbd>{i + 1}</kbd>
                <span className="option-title" title={label(o)}>
                  {label(o)}
                </span>
                {notes > 0 && <span className="badge">{notes}</span>}
              </header>
              <div className="option-shot">
                {o.pages.map((p) => (
                  // Double-click opens that page to mark it up.
                  <figure key={p.id} className="option-page" onDoubleClick={() => onOpen(p.id)}>
                    {o.pages.length > 1 && <figcaption>{p.title}</figcaption>}
                    <img src={pageUrl(p)} alt={p.title} draggable={false} />
                  </figure>
                ))}
              </div>
              <footer className="option-foot">
                <button className="btn btn-ghost btn-small" onClick={() => onOpen(o.pages[0].id)}>
                  {t("choice.open")}
                </button>
                <button className="btn btn-small choice-choose" aria-pressed={o.chosen} onClick={() => onChoose(o.pages[0].id)}>
                  <Check size={13} /> {o.chosen ? t("choice.chosen") : t("choice.choose")}
                </button>
              </footer>
            </section>
          );
        })}
      </div>
    </div>
  );
}
