import { useEffect } from "react";
import { Check, ChevronLeft, ChevronRight, LayoutGrid, X } from "lucide-react";
import type { Page } from "./api";
import { pageUrl } from "./api";
import { t } from "./i18n";

/** The options of `page`'s choice still in the review, in page order. */
export function optionsOf(pages: Page[], page: Page): Page[] {
  return page.choice ? pages.filter((p) => !p.removed && p.choice === page.choice) : [];
}

type BarProps = {
  page: Page;
  options: Page[];
  raised: boolean;
  onPick(id: string): void;
  onChoose(id: string, chosen: boolean): void;
  onCompare(): void;
};

/** Over the canvas on an option: which decision, which option, and the way to pick it. */
export function ChoiceBar({ page, options, raised, onPick, onChoose, onCompare }: BarProps) {
  const i = options.findIndex((p) => p.id === page.id);
  const step = (d: number) => options[(i + d + options.length) % options.length];
  return (
    <div className="choice-bar" data-raised={raised} onPointerDown={(e) => e.stopPropagation()}>
      <button className="icon-btn" title={t("choice.previous")} aria-label={t("choice.previous")} onClick={() => onPick(step(-1).id)}>
        <ChevronLeft />
      </button>
      <div className="choice-what">
        <span className="choice-name">{page.choice}</span>
        <span className="choice-of">{t("choice.option", { i: i + 1, n: options.length })}</span>
      </div>
      <button className="icon-btn" title={t("choice.next")} aria-label={t("choice.next")} onClick={() => onPick(step(1).id)}>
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
  options: Page[];
  onChoose(id: string): void;
  onOpen(id: string): void;
  onClose(): void;
};

/** Every option of a choice side by side, to pick one. */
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
        onChoose(options[n - 1].id);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [options, onChoose, onClose]);

  const choice = options[0]?.choice ?? "";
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
        {options.map((p, i) => (
          <section key={p.id} className="option" data-chosen={p.chosen}>
            <header className="option-head">
              <kbd>{i + 1}</kbd>
              <span className="option-title" title={p.title}>
                {p.title}
              </span>
              {p.notes.length > 0 && <span className="badge">{p.notes.length}</span>}
            </header>
            {/* A div, not a button: a button centers its content, the screenshot reads from its top. */}
            <div className="option-shot" onDoubleClick={() => onOpen(p.id)}>
              <img src={pageUrl(p)} alt={p.title} draggable={false} />
            </div>
            <footer className="option-foot">
              <button className="btn btn-ghost btn-small" onClick={() => onOpen(p.id)}>
                {t("choice.open")}
              </button>
              <button className="btn btn-small choice-choose" aria-pressed={p.chosen} onClick={() => onChoose(p.id)}>
                <Check size={13} /> {p.chosen ? t("choice.chosen") : t("choice.choose")}
              </button>
            </footer>
          </section>
        ))}
      </div>
    </div>
  );
}
