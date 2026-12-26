import { invoke } from "@tauri-apps/api/core";
import { ChevronRight, Download, ShieldAlert, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { UpdateCheckResultDto } from "../types";
import { InlineCardError } from "./ErrorBanner";

const STORAGE_SKIPPED_KEY = "feedback_hub.skipped_version";
const STORAGE_SNOOZE_UNTIL_KEY = "feedback_hub.update_snooze_until";
const STORAGE_LAST_CHECK_KEY = "feedback_hub.last_update_check_at";
const SNOOZE_MS = 24 * 60 * 60 * 1000;
const AUTO_CHECK_INTERVAL_MS = 6 * 60 * 60 * 1000;

export function parseCalverTuple(raw: string): [number, number, number] | null {
  const clean = raw.trim().replace(/^[vV]/, "");
  const parts = clean.split(".");
  if (parts.length !== 3) return null;
  const nums = parts.map((p) => Number.parseInt(p, 10));
  if (nums.some((n) => !Number.isFinite(n) || Number.isNaN(n) || n < 0)) {
    return null;
  }
  const [y, m, n] = nums;
  if (m < 1 || m > 12) return null;
  return [y, m, n];
}

export function isNewerCalver(candidate: string, current: string): boolean {
  const a = parseCalverTuple(candidate);
  const b = parseCalverTuple(current);
  if (!a || !b) return false;
  if (a[0] !== b[0]) return a[0] > b[0];
  if (a[1] !== b[1]) return a[1] > b[1];
  return a[2] > b[2];
}

export function shouldRunAutoUpdateCheck(): boolean {
  const raw = window.localStorage.getItem(STORAGE_LAST_CHECK_KEY);
  if (!raw) return true;
  const last = Number(raw);
  if (!Number.isFinite(last)) return true;
  return Date.now() - last >= AUTO_CHECK_INTERVAL_MS;
}

export function recordAutoUpdateCheckNow(): void {
  window.localStorage.setItem(STORAGE_LAST_CHECK_KEY, String(Date.now()));
}

export function shouldShowAutoUpdateDialog(res: UpdateCheckResultDto): boolean {
  if (!res.available || !res.latest_version) return false;
  if (!isNewerCalver(res.latest_version, res.current_version)) return false;
  if (res.urgency === "critical") return true;
  if (res.urgency === "silent") return false;

  const skipped = window.localStorage.getItem(STORAGE_SKIPPED_KEY);
  if (skipped && !isNewerCalver(res.latest_version, skipped)) {
    return false;
  }
  const snoozeRaw = window.localStorage.getItem(STORAGE_SNOOZE_UNTIL_KEY);
  const snoozeUntil = snoozeRaw ? Number(snoozeRaw) : 0;
  if (Number.isFinite(snoozeUntil) && Date.now() < snoozeUntil) {
    return false;
  }
  return true;
}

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

export function UpdateDialog({ open, update, onClose }: UpdateDialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [installing, setInstalling] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const isCritical = update?.urgency === "critical";

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open && update && !dialog.open) {
      setError(null);
      dialog.showModal();
    } else if (!open && dialog.open) {
      dialog.close();
    }
  }, [open, update]);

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
              {update.title_ru || `Доступно обновление ${latestVersion}`}
            </h1>
            <p className="mt-0.5 text-[12px] text-[var(--text-muted)] tabular">
              {subtitle}
            </p>
          </div>
        </div>

        {!isCritical && (
          <button
            type="button"
            onClick={handleSnooze}
            aria-label="Закрыть окно обновления"
            className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
          >
            <X size={15} strokeWidth={1.75} />
          </button>
        )}
      </div>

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

        <div className="space-y-2 border-t border-[var(--border-default)] pt-3">
          <button
            type="button"
            autoFocus
            disabled={installing}
            onClick={() => void handleInstall()}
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
                onClick={handleSnooze}
                className="h-8 flex-1 rounded-md border border-[var(--border-default)] px-2.5 text-[12px] font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
              >
                Напомнить позже
              </button>
              <button
                type="button"
                onClick={handleSkip}
                className="h-8 flex-1 rounded-md px-2.5 text-[12px] text-[var(--text-muted)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-secondary)]"
              >
                Пропустить версию
              </button>
            </div>
          )}
        </div>
      </div>
    </dialog>
  );
}
