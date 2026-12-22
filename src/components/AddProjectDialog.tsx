import { invoke } from "@tauri-apps/api/core";
import { FolderOpen, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { AddProjectRequest } from "../types";

interface AddProjectDialogProps {
  open: boolean;
  onClose: () => void;
  onCreated: () => Promise<void>;
}

export function AddProjectDialog({
  open,
  onClose,
  onCreated,
}: AddProjectDialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [name, setName] = useState("");
  const [slug, setSlug] = useState("");
  const [prefix, setPrefix] = useState("");
  const [rootPath, setRootPath] = useState("");
  const [backlogRel, setBacklogRel] = useState("docs/BACKLOG.md");
  const [areasCsv, setAreasCsv] = useState("ui,api,core,infra,other");
  const [chatIdRaw, setChatIdRaw] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      setError(null);
      dialog.showModal();
    } else if (!open && dialog.open) {
      dialog.close();
    }
  }, [open]);

  function handleNameChange(value: string) {
    setName(value);
    if (!slug) {
      const autoSlug = value
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, "-")
        .replace(/^-+|-+$/g, "");
      if (autoSlug) setSlug(autoSlug);
    }
    if (!prefix) {
      const letters = value
        .replace(/[^A-Za-z0-9]+/g, "")
        .toUpperCase()
        .slice(0, 3);
      if (letters) setPrefix(letters);
    }
  }

  async function handlePickFolder() {
    try {
      const picked = await invoke<string | null>("pick_folder");
      if (picked) {
        setRootPath(picked);
      }
    } catch (err) {
      setError(String(err));
    }
  }

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setError(null);

    const parsedChat = chatIdRaw.trim() ? Number(chatIdRaw.trim()) : null;
    if (chatIdRaw.trim() && !Number.isInteger(parsedChat)) {
      setError("ID чата должен быть целым числом (например, -1001234567890).");
      return;
    }

    const payload: AddProjectRequest = {
      slug: slug.trim(),
      name: name.trim(),
      prefix: prefix.trim(),
      root_path: rootPath.trim(),
      backlog_rel_path: backlogRel.trim() || "docs/BACKLOG.md",
      areas_csv: areasCsv.trim(),
      chat_id: parsedChat,
    };

    setSaving(true);
    try {
      await invoke<string>("add_project", { req: payload });
      setName("");
      setSlug("");
      setPrefix("");
      setRootPath("");
      setChatIdRaw("");
      await onCreated();
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <dialog
      ref={dialogRef}
      className="hub-dialog"
      aria-labelledby="add-project-title"
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
    >
      <div className="flex items-center justify-between border-b border-[var(--border-default)] px-4 py-3">
        <h1
          id="add-project-title"
          className="text-[14px] font-semibold text-[var(--text-primary)]"
        >
          Подключить проект
        </h1>
        <button
          type="button"
          onClick={onClose}
          aria-label="Закрыть окно"
          className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
        >
          <X size={15} />
        </button>
      </div>

      <form onSubmit={handleSubmit} className="space-y-3 p-4">
        <div className="grid grid-cols-3 gap-2">
          <label className="col-span-2 block">
            <span className="mb-1 block text-[11px] font-medium text-[var(--text-secondary)]">
              Название проекта
            </span>
            <input
              type="text"
              required
              autoFocus
              value={name}
              onChange={(e) => handleNameChange(e.target.value)}
              placeholder="HomeMusic"
              className="hub-input"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-[11px] font-medium text-[var(--text-secondary)]">
              Префикс
            </span>
            <input
              type="text"
              required
              maxLength={8}
              value={prefix}
              onChange={(e) => setPrefix(e.target.value.toUpperCase())}
              placeholder="HM"
              className="hub-input uppercase"
            />
          </label>
        </div>

        <label className="block">
          <span className="mb-1 block text-[11px] font-medium text-[var(--text-secondary)]">
            Slug (для команды /bind)
          </span>
          <input
            type="text"
            required
            value={slug}
            onChange={(e) => setSlug(e.target.value.toLowerCase())}
            placeholder="homemusic"
            className="hub-input"
          />
        </label>

        <div className="block">
          <span className="mb-1 block text-[11px] font-medium text-[var(--text-secondary)]">
            Папка проекта на диске
          </span>
          <div className="flex gap-2">
            <input
              type="text"
              required
              value={rootPath}
              onChange={(e) => setRootPath(e.target.value)}
              placeholder="C:/Projects/MyApp"
              className="hub-input flex-1"
            />
            <button
              type="button"
              onClick={handlePickFolder}
              title="Выбрать папку"
              className="flex h-8 shrink-0 items-center gap-1.5 rounded-md border border-[var(--border-default)] bg-[var(--bg-subtle)] px-2.5 text-[12px] text-[var(--text-primary)] hover:border-[var(--border-strong)]"
            >
              <FolderOpen size={14} />
              Обзор
            </button>
          </div>
        </div>

        <div className="grid grid-cols-2 gap-2">
          <label className="block">
            <span className="mb-1 block text-[11px] font-medium text-[var(--text-secondary)]">
              Путь к бэклогу
            </span>
            <input
              type="text"
              value={backlogRel}
              onChange={(e) => setBacklogRel(e.target.value)}
              className="hub-input"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-[11px] font-medium text-[var(--text-secondary)]">
              ID чата (необязательно)
            </span>
            <input
              type="text"
              value={chatIdRaw}
              onChange={(e) => setChatIdRaw(e.target.value)}
              placeholder="Или /bind в группе"
              className="hub-input tabular"
            />
          </label>
        </div>

        <label className="block">
          <span className="mb-1 block text-[11px] font-medium text-[var(--text-secondary)]">
            Разделы проекта (через запятую)
          </span>
          <input
            type="text"
            value={areasCsv}
            onChange={(e) => setAreasCsv(e.target.value)}
            className="hub-input"
          />
        </label>

        {error && (
          <p className="rounded-md border border-[var(--status-danger)] bg-[var(--status-danger-soft)] px-2.5 py-2 text-[12px] text-[var(--status-danger)]">
            {error}
          </p>
        )}

        <div className="flex items-center justify-end gap-2 border-t border-[var(--border-default)] pt-3">
          <button
            type="button"
            onClick={onClose}
            className="h-8 rounded-md border border-[var(--border-default)] px-3 text-[12px] text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
          >
            Отмена
          </button>
          <button
            type="submit"
            disabled={saving}
            className="h-8 rounded-md bg-[var(--accent)] px-3.5 text-[12px] font-semibold text-[oklch(0.145_0.004_260)] disabled:opacity-50"
          >
            {saving ? "Сохраняю…" : "Сохранить"}
          </button>
        </div>
      </form>
    </dialog>
  );
}
