import { invoke } from "@tauri-apps/api/core";
import { ChevronRight, FolderOpen, X } from "lucide-react";
import { useState } from "react";
import { useModalDialog } from "../hooks";
import type { AddProjectRequest, ProjectSuggestionDto } from "../types";
import { InlineCardError } from "./ErrorBanner";

interface AddProjectDialogProps {
  open: boolean;
  onClose: () => void;
  onCreated: () => Promise<void>;
}

interface AdvancedProjectFieldsProps {
  name: string;
  prefix: string;
  slug: string;
  backlogRel: string;
  areasCsv: string;
  chatIdRaw: string;
  onNameChange: (value: string) => void;
  onPrefixChange: (value: string) => void;
  onSlugChange: (value: string) => void;
  onBacklogRelChange: (value: string) => void;
  onAreasCsvChange: (value: string) => void;
  onChatIdRawChange: (value: string) => void;
}

function AdvancedProjectFields({
  name,
  prefix,
  slug,
  backlogRel,
  areasCsv,
  chatIdRaw,
  onNameChange,
  onPrefixChange,
  onSlugChange,
  onBacklogRelChange,
  onAreasCsvChange,
  onChatIdRawChange,
}: AdvancedProjectFieldsProps) {
  return (
    <details className="roster-details rounded-md border border-[var(--border-default)] bg-[var(--bg-canvas)] px-3 py-2">
      <summary className="flex items-center gap-1.5 text-[12px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)]">
        <ChevronRight
          size={13}
          strokeWidth={1.75}
          className="roster-chevron text-[var(--text-muted)]"
        />
        Дополнительные настройки
      </summary>

      <div className="mt-3 space-y-2.5 border-t border-[var(--border-default)] pt-2.5">
        <div className="grid grid-cols-3 gap-2">
          <label className="col-span-2 block">
            <span className="mb-1 block text-[11px] text-[var(--text-muted)]">
              Название
            </span>
            <input
              type="text"
              value={name}
              onChange={(e) => onNameChange(e.target.value)}
              className="hub-input"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-[11px] text-[var(--text-muted)]">
              Префикс
            </span>
            <input
              type="text"
              maxLength={8}
              value={prefix}
              onChange={(e) => onPrefixChange(e.target.value.toUpperCase())}
              className="hub-input uppercase"
            />
          </label>
        </div>

        <div className="grid grid-cols-2 gap-2">
          <label className="block">
            <span className="mb-1 block text-[11px] text-[var(--text-muted)]">
              Команда /bind
            </span>
            <input
              type="text"
              value={slug}
              onChange={(e) => onSlugChange(e.target.value.toLowerCase())}
              className="hub-input"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-[11px] text-[var(--text-muted)]">
              Бэклог
            </span>
            <input
              type="text"
              value={backlogRel}
              onChange={(e) => onBacklogRelChange(e.target.value)}
              className="hub-input"
            />
          </label>
        </div>

        <label className="block">
          <span className="mb-1 block text-[11px] text-[var(--text-muted)]">
            Теги разделов (необязательно)
          </span>
          <input
            type="text"
            value={areasCsv}
            onChange={(e) => onAreasCsvChange(e.target.value)}
            className="hub-input"
          />
        </label>

        <label className="block">
          <span className="mb-1 block text-[11px] text-[var(--text-muted)]">
            ID чата (если не через /bind)
          </span>
          <input
            type="text"
            value={chatIdRaw}
            onChange={(e) => onChatIdRawChange(e.target.value)}
            placeholder="-100…"
            className="hub-input tabular"
          />
        </label>
      </div>
    </details>
  );
}

interface FolderPickerSectionProps {
  rootPath: string;
  name: string;
  prefix: string;
  slug: string;
  onRootPathChange: (value: string) => void;
  onPickFolder: () => void;
}

function FolderPickerSection({
  rootPath,
  name,
  prefix,
  slug,
  onRootPathChange,
  onPickFolder,
}: FolderPickerSectionProps) {
  return (
    <>
      <div className="block">
        <span className="mb-1 block text-[11px] font-medium text-[var(--text-secondary)]">
          Папка проекта на диске
        </span>
        <div className="flex gap-2">
          <input
            type="text"
            required
            autoFocus
            value={rootPath}
            onChange={(e) => onRootPathChange(e.target.value)}
            placeholder="Выберите папку проекта…"
            className="hub-input flex-1"
          />
          <button
            type="button"
            onClick={onPickFolder}
            className="flex h-8 shrink-0 items-center gap-1.5 rounded-md border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-3 text-[12px] font-medium text-[var(--text-primary)] hover:border-[var(--accent)]"
          >
            <FolderOpen size={14} strokeWidth={1.75} />
            Выбрать
          </button>
        </div>
      </div>

      {rootPath.trim() && (
        <div className="rounded-md border border-[var(--border-default)] bg-[var(--bg-canvas)] px-3 py-2 text-[12px]">
          <div className="flex items-center justify-between gap-2">
            <span className="truncate font-medium text-[var(--text-primary)]">
              {name || "Проект"}
            </span>
            <span className="shrink-0 rounded bg-[var(--bg-subtle)] px-1.5 py-0.5 text-[11px] font-medium text-[var(--accent)] tabular">
              #{prefix || "PRJ"}
            </span>
          </div>
          <p className="mt-1 text-[11px] text-[var(--text-muted)]">
            После сохранения отправьте в Telegram-группе{" "}
            <code className="text-[var(--text-secondary)]">
              /bind {slug || "project"}
            </code>
          </p>
        </div>
      )}
    </>
  );
}

export function AddProjectDialog({
  open,
  onClose,
  onCreated,
}: AddProjectDialogProps) {
  const [rootPath, setRootPath] = useState("");
  const [name, setName] = useState("");
  const [slug, setSlug] = useState("");
  const [prefix, setPrefix] = useState("");
  const [backlogRel, setBacklogRel] = useState("docs/BACKLOG.md");
  const [areasCsv, setAreasCsv] = useState("ui,api,core,infra,other");
  const [chatIdRaw, setChatIdRaw] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const dialogRef = useModalDialog(open, () => setError(null));

  async function applyFolderSuggestion(folder: string) {
    setRootPath(folder);
    if (!folder.trim()) return;
    try {
      const suggestion = await invoke<ProjectSuggestionDto>(
        "inspect_project_folder",
        { path: folder },
      );
      setName(suggestion.name);
      setSlug(suggestion.slug);
      setPrefix(suggestion.prefix);
      setBacklogRel(suggestion.backlog_rel_path);
    } catch {
      // Fall back silently if folder path is still being typed
    }
  }

  async function handlePickFolder() {
    try {
      const picked = await invoke<string | null>("pick_folder");
      if (picked) {
        await applyFolderSuggestion(picked);
      }
    } catch (err) {
      setError(String(err));
    }
  }

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setError(null);

    if (!rootPath.trim()) {
      setError("Выберите папку проекта.");
      return;
    }

    const parsedChat = chatIdRaw.trim() ? Number(chatIdRaw.trim()) : null;
    if (chatIdRaw.trim() && !Number.isInteger(parsedChat)) {
      setError("ID чата должен быть целым числом (например, -1001234567890).");
      return;
    }

    const payload: AddProjectRequest = {
      slug: (slug.trim() || "project").toLowerCase(),
      name: name.trim() || slug.trim() || "Проект",
      prefix: (prefix.trim() || "PRJ").toUpperCase(),
      root_path: rootPath.trim(),
      backlog_rel_path: backlogRel.trim() || "docs/BACKLOG.md",
      areas_csv: areasCsv.trim(),
      chat_id: parsedChat,
    };

    setSaving(true);
    try {
      await invoke<string>("add_project", { req: payload });
      setRootPath("");
      setName("");
      setSlug("");
      setPrefix("");
      setBacklogRel("docs/BACKLOG.md");
      setAreasCsv("ui,api,core,infra,other");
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
          <X size={15} strokeWidth={1.75} />
        </button>
      </div>

      <form onSubmit={handleSubmit} className="space-y-3 p-4">
        <FolderPickerSection
          rootPath={rootPath}
          name={name}
          prefix={prefix}
          slug={slug}
          onRootPathChange={(val) => void applyFolderSuggestion(val)}
          onPickFolder={() => void handlePickFolder()}
        />

        <AdvancedProjectFields
          name={name}
          prefix={prefix}
          slug={slug}
          backlogRel={backlogRel}
          areasCsv={areasCsv}
          chatIdRaw={chatIdRaw}
          onNameChange={setName}
          onPrefixChange={setPrefix}
          onSlugChange={setSlug}
          onBacklogRelChange={setBacklogRel}
          onAreasCsvChange={setAreasCsv}
          onChatIdRawChange={setChatIdRaw}
        />

        {error && <InlineCardError message={error} />}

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
            disabled={saving || !rootPath.trim()}
            className="h-8 rounded-md bg-[var(--accent)] px-3.5 text-[12px] font-semibold text-[oklch(0.145_0.004_260)] disabled:opacity-50"
          >
            {saving ? "Сохраняю…" : "Подключить"}
          </button>
        </div>
      </form>
    </dialog>
  );
}
