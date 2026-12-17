import { useEffect, useState, type MouseEvent as ReactMouseEvent } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { t } from "./i18n";

const win = getCurrentWindow();

/**
 * Resizing the window hands keyboard focus to the native frame; take it back so
 * shortcuts (Ctrl+Enter, Ctrl+K…) keep working without another click.
 */
function refocus() {
  win.setFocus().catch(() => undefined);
  window.focus();
}

/** Keep these buttons from taking keyboard focus from the page. */
const noFocus = (e: ReactMouseEvent) => e.preventDefault();

/** Minimize / maximize / close, drawn by the app since the top bar is the title bar. */
export function WindowControls() {
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    win.isMaximized().then(setMaximized);
    const off = win.onResized(() => {
      win.isMaximized().then(setMaximized);
      refocus();
    });
    return () => {
      off.then((f) => f());
    };
  }, []);
  return (
    <div className="window-controls">
      <button tabIndex={-1} onMouseDown={noFocus} aria-label={t("window.minimize")} title={t("window.minimize")} onClick={() => win.minimize()}>
        <svg viewBox="0 0 10 10"><path d="M0 5h10" /></svg>
      </button>
      <button
        tabIndex={-1}
        onMouseDown={noFocus}
        aria-label={maximized ? t("window.restore") : t("window.maximize")}
        title={maximized ? t("window.restore") : t("window.maximize")}
        onClick={() => win.toggleMaximize()}
      >
        {maximized ? (
          <svg viewBox="0 0 10 10"><path d="M2 2V0.5h7.5V8H8M0.5 2h7.5v7.5H0.5z" /></svg>
        ) : (
          <svg viewBox="0 0 10 10"><path d="M0.5 0.5h9v9h-9z" /></svg>
        )}
      </button>
      <button className="close" tabIndex={-1} onMouseDown={noFocus} aria-label={t("window.close")} title={t("window.close")} onClick={() => win.close()}>
        <svg viewBox="0 0 10 10"><path d="M0.5 0.5l9 9M9.5 0.5l-9 9" /></svg>
      </button>
    </div>
  );
}
