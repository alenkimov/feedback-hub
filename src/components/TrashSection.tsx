import { invoke } from "@tauri-apps/api/core";
import { ChevronRight, RotateCcw, Trash2, X } from "lucide-react";
import { useState } from "react";
import { kindLabel } from "../format";
import type { TicketDto } from "../types";
import { InlineCardError } from "./ErrorBanner";

interface TrashSectionProps {
  slug: string;
  items: TicketDto[];
  onChanged: () => Promise<void>;
}

export function TrashSection({ slug, items, onChanged }: TrashSectionProps) {
  const [confirmEmpty, setConfirmEmpty] = useState(false);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  if (items.length === 0) {
    return null;
  }

  async function handleRestore(ticketId: string) {
    setBusyId(ticketId);
    setError(null);
    try {
      await invoke("restore_ticket", { slug, ticketId });
      await onChanged();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handlePurge(ticketId: string) {
    setBusyId(ticketId);
    setError(null);
    try {
      await invoke("purge_ticket", { slug, ticketId });
      await onChanged();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleEmptyTrash() {
    setBusyId("__all__");
    setError(null);
    try {
      await invoke("empty_trash", { slug });
      setConfirmEmpty(false);
      await onChanged();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusyId(null);
    }
  }

  return (
    <div className="border-t border-[var(--border-default)] px-3.5 py-2">
      <details className="roster-details">
        <summary className="flex items-center justify-between gap-2 py-0.5 text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)]">
          <span className="flex items-center gap-1.5">
            <ChevronRight
              size={13}
              strokeWidth={1.75}
              className="roster-chevron text-[var(--text-muted)]"
            />
            <Trash2
              size={12}
              strokeWidth={1.75}
              className="text-[var(--text-muted)]"
            />
            <span>Корзина</span>
          </span>
          <span className="rounded bg-[var(--bg-subtle)] px-1.5 py-0.5 text-[11px] font-medium text-[var(--text-secondary)] tabular">
            {items.length}
          </span>
        </summary>

        <div className="mt-2 space-y-2 border-t border-[var(--border-default)] pt-2">
          {error && <InlineCardError message={error} />}
          <div className="flex items-center justify-between gap-2">
            <span className="text-[11px] text-[var(--text-muted)]">
              Скрыты из очереди и QUEUE.md
            </span>
            {confirmEmpty ? (
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  disabled={busyId === "__all__"}
                  onClick={() => void handleEmptyTrash()}
                  className="h-6 rounded bg-[var(--status-danger)] px-2 text-[11px] font-semibold text-[oklch(0.145_0.004_260)] disabled:opacity-50"
                >
                  Да, очистить
                </button>
                <button
                  type="button"
                  onClick={() => setConfirmEmpty(false)}
                  className="h-6 rounded border border-[var(--border-default)] px-2 text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                >
                  Отмена
                </button>
              </div>
            ) : (
              <button
                type="button"
                onClick={() => setConfirmEmpty(true)}
                className="h-6 rounded border border-[var(--border-default)] px-2 text-[11px] font-medium text-[var(--status-danger)] hover:border-[var(--status-danger)] hover:bg-[var(--status-danger-soft)]"
              >
                Очистить корзину
              </button>
            )}
          </div>

          <ul className="divide-y divide-[var(--border-default)] border-t border-[var(--border-default)]">
            {items.map((t) => (
              <li
                key={t.id}
                className="flex items-center justify-between gap-2 py-1.5"
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5 text-[11px] text-[var(--text-muted)]">
                    <span className="font-semibold text-[var(--text-secondary)] tabular">
                      #{t.id}
                    </span>
                    <span>{kindLabel(t.kind)}</span>
                  </div>
                  <p className="truncate text-[12px] text-[var(--text-secondary)]">
                    {t.title}
                  </p>
                </div>

                <div className="flex shrink-0 items-center gap-1">
                  <button
                    type="button"
                    disabled={busyId === t.id}
                    onClick={() => void handleRestore(t.id)}
                    title="Восстановить в очередь"
                    aria-label={`Восстановить тикет #${t.id}`}
                    className="flex h-6 w-6 items-center justify-center rounded text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--status-ok)] disabled:opacity-40"
                  >
                    <RotateCcw size={12} strokeWidth={1.75} />
                  </button>
                  <button
                    type="button"
                    disabled={busyId === t.id}
                    onClick={() => void handlePurge(t.id)}
                    title="Удалить навсегда"
                    aria-label={`Удалить тикет #${t.id} навсегда`}
                    className="flex h-6 w-6 items-center justify-center rounded text-[var(--text-muted)] hover:bg-[var(--status-danger-soft)] hover:text-[var(--status-danger)] disabled:opacity-40"
                  >
                    <X size={13} strokeWidth={1.75} />
                  </button>
                </div>
              </li>
            ))}
          </ul>
        </div>
      </details>
    </div>
  );
}
