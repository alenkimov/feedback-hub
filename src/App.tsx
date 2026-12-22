import { invoke } from "@tauri-apps/api/core";
import { AlertTriangle, Check, Copy, KeyRound, Plus, RefreshCw } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { AddProjectDialog } from "./components/AddProjectDialog";
import { ProjectCard } from "./components/ProjectCard";
import { formatSyncTime, telegramStateLabel } from "./format";
import type { DashboardDto } from "./types";

function telegramDotClass(state: string): string {
  if (state === "connected") return "bg-[var(--status-ok)]";
  if (state === "reconnecting" || state === "starting") {
    return "bg-[var(--status-warn)]";
  }
  return "bg-[var(--status-danger)]";
}

export function App() {
  const [data, setData] = useState<DashboardDto | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [addOpen, setAddOpen] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [copiedClaim, setCopiedClaim] = useState(false);

  async function copyClaimCommand(code: string) {
    try {
      await navigator.clipboard.writeText(`/claim ${code}`);
      setCopiedClaim(true);
      window.setTimeout(() => setCopiedClaim(false), 1600);
    } catch {
      // Clipboard fallback ignored
    }
  }

  const loadDashboard = useCallback(async () => {
    try {
      const next = await invoke<DashboardDto>("get_dashboard");
      setData(next);
      setLoadError(null);
    } catch (err) {
      setLoadError(String(err));
    }
  }, []);

  useEffect(() => {
    void loadDashboard();
    const timer = window.setInterval(() => {
      void loadDashboard();
    }, 5000);
    return () => window.clearInterval(timer);
  }, [loadDashboard]);

  async function handleRefresh() {
    setRefreshing(true);
    try {
      await invoke("refresh_chats");
      window.setTimeout(() => {
        void loadDashboard().finally(() => setRefreshing(false));
      }, 900);
    } catch {
      await loadDashboard();
      setRefreshing(false);
    }
  }

  return (
    <div className="tray-shell">
      {/* Top Status Strip (48px) */}
      <header className="flex h-12 shrink-0 items-center justify-between gap-2 border-b border-[var(--border-default)] bg-[var(--bg-surface)] px-3.5">
        <div className="flex min-w-0 items-center gap-2">
          <span
            title={`Telegram: ${telegramStateLabel(data?.telegram_state ?? "starting")}`}
            className={`h-2 w-2 shrink-0 rounded-full ${telegramDotClass(data?.telegram_state ?? "starting")}`}
          />
          <span className="truncate text-[13px] font-semibold text-[var(--text-primary)]">
            {data?.bot_username ? `@${data.bot_username}` : "Feedback Hub"}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {/* Helium Bridge live pill */}
          <span
            title={
              data?.bridge_alive
                ? "Antigravity Sidecar подключён и разбирает тикеты на Helium"
                : "Откройте Antigravity IDE, чтобы запустить авторазбор Helium"
            }
            className={`flex items-center gap-1.5 rounded-full px-2 py-0.5 text-[11px] font-medium ${
              data?.bridge_alive
                ? "bg-[var(--status-ok-soft)] text-[var(--status-ok)]"
                : "bg-[var(--status-warn-soft)] text-[var(--status-warn)]"
            }`}
          >
            <span
              className={`h-1.5 w-1.5 rounded-full ${
                data?.bridge_alive
                  ? "bg-[var(--status-ok)]"
                  : "bg-[var(--status-warn)]"
              }`}
            />
            {data?.bridge_alive ? "Helium" : "Ждёт AGY"}
          </span>

          {/* Daily Helium quota */}
          <span
            title="Дневной лимит авторазборов Helium"
            className="rounded-md border border-[var(--border-default)] bg-[var(--bg-canvas)] px-1.5 py-0.5 text-[11px] font-medium text-[var(--text-secondary)] tabular"
          >
            {data ? `${data.daily_triage_count} / ${data.daily_triage_limit}` : "—"}
          </span>

          <button
            type="button"
            onClick={handleRefresh}
            disabled={refreshing}
            title="Обновить чаты и участников"
            aria-label="Обновить чаты и участников"
            className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)] disabled:opacity-50"
          >
            <RefreshCw size={14} className={refreshing ? "animate-spin" : ""} />
          </button>

          <button
            type="button"
            onClick={() => setAddOpen(true)}
            title="Добавить проект"
            aria-label="Добавить проект"
            className="flex h-7 w-7 items-center justify-center rounded-md bg-[var(--accent-soft)] text-[var(--accent)] hover:bg-[var(--accent)] hover:text-[oklch(0.145_0.004_260)]"
          >
            <Plus size={15} />
          </button>
        </div>
      </header>

      {/* One-time Owner Claim Banner (shown only until owner claims bot via /claim <code>) */}
      {data?.claim_code && (
        <div className="flex shrink-0 items-center justify-between gap-2 border-b border-[var(--border-default)] bg-[var(--accent-soft)] px-3.5 py-2 text-[12px] text-[var(--text-primary)]">
          <div className="flex min-w-0 items-center gap-2">
            <KeyRound size={14} className="shrink-0 text-[var(--accent)]" />
            <span className="truncate">
              Назначьте владельца: отправьте боту{" "}
              <code className="font-semibold text-[var(--accent)] tabular">
                /claim {data.claim_code}
              </code>
            </span>
          </div>
          <button
            type="button"
            onClick={() => copyClaimCommand(data.claim_code ?? "")}
            className="flex h-6 shrink-0 items-center gap-1 rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 text-[11px] font-medium text-[var(--text-primary)]"
          >
            {copiedClaim ? <Check size={11} /> : <Copy size={11} />}
            {copiedClaim ? "Готово" : "Копия"}
          </button>
        </div>
      )}

      {/* Degraded / Error Banner */}
      {(data?.last_error || loadError) && (
        <div className="flex shrink-0 items-center gap-2 border-b border-[var(--border-default)] bg-[var(--status-danger-soft)] px-3.5 py-2 text-[12px] text-[var(--status-danger)]">
          <AlertTriangle size={14} className="shrink-0" />
          <span className="truncate">{data?.last_error ?? loadError}</span>
        </div>
      )}

      {/* Main Scrollable Project List */}
      <main className="tray-scroll flex-1">
        {data && data.projects.length === 0 ? (
          <div className="flex h-full flex-col items-center justify-center px-6 text-center">
            <p className="text-[14px] font-semibold text-[var(--text-primary)]">
              Проекты ещё не подключены
            </p>
            <p className="mt-1.5 text-[12px] text-[var(--text-secondary)]">
              Добавьте папку проекта, затем отправьте{" "}
              <code className="rounded bg-[var(--bg-subtle)] px-1 py-0.5 text-[11px] text-[var(--accent)]">
                /bind &lt;slug&gt;
              </code>{" "}
              в нужном Telegram-чате.
            </p>
            <button
              type="button"
              onClick={() => setAddOpen(true)}
              className="mt-4 flex h-8 items-center gap-1.5 rounded-md bg-[var(--accent)] px-3.5 text-[12px] font-semibold text-[oklch(0.145_0.004_260)]"
            >
              <Plus size={14} />
              Подключить проект
            </button>
          </div>
        ) : (
          <div>
            {(data?.projects ?? []).map((proj) => (
              <ProjectCard
                key={proj.slug}
                project={proj}
                onChanged={loadDashboard}
              />
            ))}
          </div>
        )}
      </main>

      {/* Compact Footer Strip */}
      <footer className="flex h-8 shrink-0 items-center justify-between border-t border-[var(--border-default)] bg-[var(--bg-surface)] px-3.5 text-[11px] text-[var(--text-muted)]">
        <span>
          Telegram: {telegramStateLabel(data?.telegram_state ?? "starting")}
        </span>
        <span className="tabular">
          Синхронизация: {formatSyncTime(data?.last_sync_at ?? null)}
        </span>
      </footer>

      <AddProjectDialog
        open={addOpen}
        onClose={() => setAddOpen(false)}
        onCreated={loadDashboard}
      />
    </div>
  );
}

export default App;
