import { invoke } from "@tauri-apps/api/core";
import { ChevronRight, Download, ShieldAlert, X } from "lucide-react";
import { useState } from "react";
import {
  isNewerCalver,
  parseCalverTuple,
  recordAutoUpdateCheckNow,
  shouldRunAutoUpdateCheck,
  shouldShowAutoUpdateDialog,
  SNOOZE_MS,
  STORAGE_SKIPPED_KEY,
  STORAGE_SNOOZE_UNTIL_KEY,
} from "../calver";
import { useModalDialog } from "../hooks";
import type { UpdateCheckResultDto } from "../types";
import { InlineCardError } from "./ErrorBanner";

export {
  isNewerCalver,
  parseCalverTuple,
  recordAutoUpdateCheckNow,
  shouldRunAutoUpdateCheck,
  shouldShowAutoUpdateDialog,
};

function formatSizeMb(sizeBytes: number | null): string | null {
  if (!sizeBytes || sizeBytes <= 0) return null;
  const mb = sizeBytes / (1024 * 1024);
  return `${mb.toFixed(1)} МБ`;
}

interface UpdateDialogProps {
  open: boolean;
  update: UpdateCheckResultDto | null;
  onClose: () => void;
}

interface UpdateDialogHeaderProps {
  isCritical: boolean;
  title: string;
  subtitle: string;
  onSnooze: () => void;
}

function UpdateDialogHeader({
  isCritical,
  title,
  subtitle,
  onSnooze,
}: UpdateDialogHeaderProps) {
  return (
    <div className="flex items-start justify-between gap-3 border-b border-[var(--border-default)] px-4 py-3">
      <div className="flex min-w-0 items-start gap-2.5">
        <div className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-md bg-[var(--accent-soft)] text-[var(--accent)]">
          {isCritical ? (
            <ShieldAlert size={16} strokeWidth={1.75} />
          ) : (
            <Download size={16} strokeWidth={1.75} />
          )}
        </div>
        <div className="min-w-0">
          <h1
            id="update-dialog-title"
            className="text-[14px] font-semibold text-[var(--text-primary)] tabular"
          >
            {title}
          </h1>
          <p className="mt-0.5 text-[12px] text-[var(--text-muted)] tabular">
            {subtitle}
          </p>
        </div>
      </div>

      {!isCritical && (
        <button
          type="button"
          onClick={onSnooze}
          aria-label="Закрыть окно обновления"
          className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
        >
          <X size={15} strokeWidth={1.75} />
        </button>
      )}
    </div>
  );
}

interface UpdateDialogActionsProps {
  installing: boolean;
  isCritical: boolean;
  onInstall: () => void;
  onSnooze: () => void;
  onSkip: () => void;
}

function UpdateDialogActions({
  installing,
  isCritical,
  onInstall,
  onSnooze,
  onSkip,
}: UpdateDialogActionsProps) {
  return (
    <div className="space-y-2 border-t border-[var(--border-default)] pt-3">
      <button
        type="button"
        autoFocus
        disabled={installing}
        onClick={onInstall}
        className="flex h-8 w-full items-center justify-center gap-1.5 rounded-md bg-[var(--accent)] px-3.5 text-[13px] font-semibold text-[oklch(0.145_0.004_260)] disabled:opacity-50"
      >
        <Download size={14} strokeWidth={1.75} />
        {installing
          ? "Загружаю обновление…"
          : isCritical
            ? "Обновить сейчас"
            : "Обновить"}
      </button>

      {!isCritical && (
        <div className="flex items-center justify-between gap-2">
          <button
            type="button"
            onClick={onSnooze}
            className="h-8 flex-1 rounded-md border border-[var(--border-default)] px-2.5 text-[12px] font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
          >
            Напомнить позже
          </button>
          <button
            type="button"
            onClick={onSkip}
            className="h-8 flex-1 rounded-md px-2.5 text-[12px] text-[var(--text-muted)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-secondary)]"
          >
            Пропустить версию
          </button>
        </div>
      )}
    </div>
  );
}

export function UpdateDialog({ open, update, onClose }: UpdateDialogProps) {
  const [installing, setInstalling] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const dialogRef = useModalDialog(Boolean(open && update), () => setError(null));

  const isCritical = update?.urgency === "critical";

  if (!update || !update.latest_version) {
    return <dialog ref={dialogRef} className="hub-dialog" />;
  }

  const latestVersion = update.latest_version;
  const sizeLabel = formatSizeMb(update.size_bytes);
  const subtitle = sizeLabel
    ? `Текущая: ${update.current_version} · ${sizeLabel}`
    : `Текущая: ${update.current_version}`;

  async function handleInstall() {
    if (!update?.download_url) {
      setError("Ссылка на скачивание обновления не найдена в манифесте.");
      return;
    }
    setInstalling(true);
    setError(null);
    try {
      await invoke<string>("install_update", {
        url: update.download_url,
        sha256: update.sha256,
      });
      if (!isCritical) {
        onClose();
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setInstalling(false);
    }
  }

  function handleSnooze() {
    window.localStorage.setItem(
      STORAGE_SNOOZE_UNTIL_KEY,
      String(Date.now() + SNOOZE_MS),
    );
    onClose();
  }

  function handleSkip() {
    window.localStorage.setItem(STORAGE_SKIPPED_KEY, latestVersion);
    onClose();
  }

  return (
    <dialog
      ref={dialogRef}
      className="hub-dialog"
      aria-labelledby="update-dialog-title"
      onCancel={(e) => {
        e.preventDefault();
        if (!isCritical) {
          handleSnooze();
        }
      }}
    >
      <UpdateDialogHeader
        isCritical={isCritical}
        title={update.title_ru || `Доступно обновление ${latestVersion}`}
        subtitle={subtitle}
        onSnooze={handleSnooze}
      />

      <div className="space-y-3 p-4">
        {isCritical && (
          <p className="rounded-md bg-[var(--status-danger-soft)] px-3 py-2 text-[13px] text-[var(--status-danger)]">
            Текущая версия устарела и несовместима с новыми обновлениями.
            Установите версию {latestVersion}, чтобы продолжить работу.
          </p>
        )}

        <div>
          <h2 className="mb-1.5 text-[13px] font-semibold text-[var(--text-primary)]">
            Что нового
          </h2>
          <ul className="list-disc space-y-1 pl-4 text-[13px] text-[var(--text-secondary)]">
            {update.release_notes_ru.map((note, idx) => (
              <li key={idx}>{note}</li>
            ))}
          </ul>
        </div>

        {(update.technical_notes || update.sha256) && (
          <details className="roster-details border-t border-[var(--border-default)] pt-2">
            <summary className="flex items-center gap-1.5 text-[12px] text-[var(--text-muted)] hover:text-[var(--text-secondary)]">
              <ChevronRight
                size={13}
                strokeWidth={1.75}
                className="roster-chevron"
              />
              Технические детали
            </summary>
            <div className="mt-2 space-y-1 text-[12px] text-[var(--text-muted)] tabular">
              {update.technical_notes && <p>{update.technical_notes}</p>}
              {update.sha256 && (
                <p className="break-all font-mono text-[11px]">
                  SHA-256: {update.sha256}
                </p>
              )}
            </div>
          </details>
        )}

        {error && <InlineCardError message={error} />}

        <UpdateDialogActions
          installing={installing}
          isCritical={isCritical}
          onInstall={() => void handleInstall()}
          onSnooze={handleSnooze}
          onSkip={handleSkip}
        />
      </div>
    </dialog>
  );
}
