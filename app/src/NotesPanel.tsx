import { useEffect, useRef, useState } from "react";
import { FileText, ImagePlus, Layers, MessageSquarePlus, Trash2, X } from "lucide-react";
import type { ApiError, Note, Page, Project } from "./api";
import { pageUrl } from "./api";
import { t, type Key } from "./i18n";

type Props = {
  project: Project;
  page: Page;
  selectedId: string | null;
  issues: ApiError["issues"];
  onSelect(id: string | null): void;
  onGoTo(pageId: string, noteId: string | null): void;
  onEdit(id: string, comment: string, pageLevel: boolean): Promise<ApiError | null>;
  onDelete(id: string, pageLevel: boolean): void;
  /** Pick an image that shows what the note means. */
  onAttach(id: string): void;
  onDetach(id: string): void;
  onAdd(kind: "page" | "review", comment: string): Promise<ApiError | null>;
};

function Editor(props: { initial: string; placeholder: string; optional?: boolean; focus?: boolean; onSave(text: string): void; onCancel(): void }) {
  const [text, setText] = useState(props.initial);
  const box = useRef<HTMLTextAreaElement>(null);
  // Asked to take the keys (the note was clicked here): take them, keeping what is written.
  const focus = props.focus ?? true;
  useEffect(() => {
    if (focus) box.current?.focus();
  }, [focus]);
  return (
    <div onClick={(e) => e.stopPropagation()}>
      <textarea
        ref={box}
        className="editor"
        value={text}
        placeholder={props.placeholder}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter" && !e.shiftKey) {
            e.preventDefault();
            if (text.trim() || props.optional) props.onSave(text);
          }
          if (e.key === "Escape") props.onCancel();
        }}
      />
      <div className="editor-actions">
        <span>
          <kbd>Enter</kbd> · <kbd>Esc</kbd>
        </span>
        <span style={{ display: "flex", gap: 6 }}>
          <button className="btn btn-ghost" onClick={props.onCancel}>
            {t("notes.cancel")}
          </button>
          <button className="btn btn-primary" disabled={!text.trim() && !props.optional} onClick={() => props.onSave(text)}>
            {t("notes.save")}
          </button>
        </span>
      </div>
    </div>
  );
}

function issueText(issue: NonNullable<ApiError["issues"]>[number], project: Project): string {
  const page = project.pages.find((p) => p.id === issue.pageId);
  const n = page?.notes.find((x) => x.id === issue.noteId)?.n ?? "?";
  const key = `issue.${issue.reason}` as Key;
  const vars = { n, page: page?.title ?? "", reason: issue.reason };
  try {
    return t(key, vars);
  } catch {
    return t("issue.other", vars);
  }
}

export function NotesPanel(props: Props) {
  const { page, project, selectedId } = props;
  const [editing, setEditing] = useState<string | null>(null);
  // Opened by clicking the note here: write at once. Selected on the canvas: the
  // keys stay with the canvas (arrows nudge the note) until the text is clicked.
  const [typing, setTyping] = useState(false);
  const [adding, setAdding] = useState<"page" | "review" | null>(null);

  const fromPanel = useRef(false);
  useEffect(() => {
    setEditing(selectedId);
    setTyping(fromPanel.current);
    fromPanel.current = false;
  }, [selectedId]);

  // Detector labels ("Color region", "Manual region") are for agents; people see the kind.
  const kindLabel = (n: Note) => t(`kind.${n.kind}`);

  return (
    <aside className="panel notes" onClick={() => props.onSelect(null)}>
      <div className="panel-head">
        {t("notes.title")}
        <span className="count">{page.notes.length}</span>
      </div>
      <div className="panel-body">
        {props.issues && props.issues.length > 0 && (
          <div className="issues" onClick={(e) => e.stopPropagation()}>
            <div className="issues-title">{t("finish.issues")}</div>
            {props.issues.map((i, k) => (
              <button key={k} onClick={() => i.pageId && props.onGoTo(i.pageId, i.noteId)}>
                {issueText(i, project)}
              </button>
            ))}
          </div>
        )}

        {page.notes.length === 0 && <div className="notes-empty">{t("notes.empty")}</div>}
        {page.notes.map((n) => (
          <div
            key={n.id}
            className="note"
            aria-selected={n.id === selectedId}
            onClick={(e) => {
              e.stopPropagation();
              // Selecting another note: the effect below opens it and needs to know it came from here.
              if (n.id !== selectedId) fromPanel.current = true;
              props.onSelect(n.id);
              setEditing(n.id);
              setTyping(true);
            }}
          >
            <span className={`pin${n.kind === "move" ? " move" : n.kind === "page" ? " page" : ""}`}>{n.n}</span>
            <div className="note-body">
              <div className="note-kind">
                {kindLabel(n)}
                {n.parent?.state === "child" && <span>· {t("notes.childOf", { n: n.parent.n ?? "?" })}</span>}
                {n.parent?.state === "unconfirmed" && <span className="warn">· {t("notes.unconfirmed", { n: n.parent.n ?? "?" })}</span>}
              </div>
              {editing === n.id ? (
                <Editor
                  key={n.id}
                  focus={typing}
                  initial={n.comment ?? ""}
                  optional={n.kind === "move"}
                  placeholder={n.kind === "move" ? t("notes.movePlaceholder") : t("notes.placeholder")}
                  onCancel={() => setEditing(null)}
                  onSave={async (text) => {
                    if (!(await props.onEdit(n.id, text, true))) setEditing(null);
                  }}
                />
              ) : (
                <div className={`note-text${n.comment ? "" : " empty"}`}>{n.comment || t("notes.movePlaceholder")}</div>
              )}
              {(() => {
                const ref = n.reference ? project.pages.find((p) => p.id === n.reference && !p.removed) : undefined;
                return (
                  ref && (
                    <div className="note-ref" onClick={(e) => e.stopPropagation()}>
                      <button className="note-ref-open" title={t("notes.openAttached")} onClick={() => props.onGoTo(ref.id, null)}>
                        <img src={pageUrl(ref)} alt="" draggable={false} />
                        <span>{ref.title}</span>
                      </button>
                      <button className="icon-btn" title={t("notes.detach")} aria-label={t("notes.detach")} onClick={() => props.onDetach(n.id)}>
                        <X />
                      </button>
                    </div>
                  )
                );
              })()}
            </div>
            <button
              className="icon-btn note-attach"
              title={t("notes.attach")}
              aria-label={t("notes.attach")}
              onClick={(e) => {
                e.stopPropagation();
                props.onAttach(n.id);
              }}
            >
              <ImagePlus />
            </button>
            <button
              className="icon-btn note-del"
              title={t("notes.delete")}
              aria-label={t("notes.delete")}
              onClick={(e) => {
                e.stopPropagation();
                props.onDelete(n.id, true);
              }}
            >
              <Trash2 />
            </button>
          </div>
        ))}

        {adding === "page" ? (
          <div className="note">
            <span className="pin page">{page.notes.length + 1}</span>
            <Editor
              initial=""
              placeholder={t("notes.placeholder")}
              onCancel={() => setAdding(null)}
              onSave={async (text) => {
                if (!(await props.onAdd("page", text))) setAdding(null);
              }}
            />
            <span />
          </div>
        ) : (
          <div className="add-row" onClick={(e) => e.stopPropagation()}>
            <button className="btn btn-ghost" onClick={() => setAdding("page")}>
              <FileText size={14} /> {t("notes.pageNote")}
            </button>
          </div>
        )}

        <div className="notes-section" onClick={(e) => e.stopPropagation()}>
          <div className="notes-section-head">{t("notes.review")}</div>
          {project.reviewNotes.length === 0 && adding !== "review" && <div className="notes-empty">{t("notes.reviewEmpty")}</div>}
          {project.reviewNotes.map((r) => (
            <div key={r.id} className="note" aria-selected={editing === r.id} onClick={() => setEditing(r.id)}>
              <span className="pin page">
                <Layers size={12} />
              </span>
              <div className="note-body">
                {editing === r.id ? (
                  <Editor
                    initial={r.comment}
                    placeholder={t("notes.placeholder")}
                    onCancel={() => setEditing(null)}
                    onSave={async (text) => {
                      if (!(await props.onEdit(r.id, text, false))) setEditing(null);
                    }}
                  />
                ) : (
                  <div className="note-text">{r.comment}</div>
                )}
              </div>
              <button
                className="icon-btn note-del"
                title={t("notes.delete")}
                aria-label={t("notes.delete")}
                onClick={(e) => {
                  e.stopPropagation();
                  props.onDelete(r.id, false);
                }}
              >
                <Trash2 />
              </button>
            </div>
          ))}
          {adding === "review" ? (
            <div className="note">
              <span className="pin page">
                <Layers size={12} />
              </span>
              <Editor
                initial=""
                placeholder={t("notes.placeholder")}
                onCancel={() => setAdding(null)}
                onSave={async (text) => {
                  if (!(await props.onAdd("review", text))) setAdding(null);
                }}
              />
              <span />
            </div>
          ) : (
            <div className="add-row">
              <button className="btn btn-ghost" onClick={() => setAdding("review")}>
                <MessageSquarePlus size={14} /> {t("notes.reviewNote")}
              </button>
            </div>
          )}
        </div>
      </div>
    </aside>
  );
}
