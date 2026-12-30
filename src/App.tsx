import { invoke } from "@tauri-apps/api/core";
import { Check, Copy, Download, KeyRound, Plus, RefreshCw } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import telegramBrandIcon from "./assets/brand-icons/telegram.svg";
import { AddProjectDialog } from "./components/AddProjectDialog";
import { ErrorBanner } from "./components/ErrorBanner";
import { ProjectCard } from "./components/ProjectCard";
import {
  recordAutoUpdateCheckNow,
  shouldRunAutoUpdateCheck,
  shouldShowAutoUpdateDialog,
  UpdateDialog,
} from "./components/UpdateDialog";
import { telegramStateLabel } from "./format";
import { useCopyFlash } from "./hooks";
import type { DashboardDto, UpdateCheckResultDto } from "./types";

function telegramDotClass(state: string): string {
  if (state === "connected") return "bg-[var(--status-ok)]";
  if (state === "reconnecting" || state === "starting") {
    return "bg-[var(--status-warn)]";
  }
  return "bg-[var(--status-danger)]";
}

interface AppHeaderProps {
  data: DashboardDto | null;
  refreshing: boolean;
  onRefresh: () => void;
  onAddProject: () => void;
}

function AppHeader({
  data,
  refreshing,
  onRefresh,
  onAddProject,
}: AppHeaderProps) {
  return (
    <header className="flex h-12 shrink-0 flex-nowrap items-center justify-between gap-2 border-b border-[var(--border-default)] bg-[var(--bg-surface)] px-3.5">
      <div className="flex min-w-0 items-center gap-2">
        <div className="relative shrink-0">
          <img
            src={telegramBrandIcon}
            alt="Telegram"
            className="h-4 w-4 rounded-[4.5px]"
          />
          <span
            title={`Telegram: ${telegramStateLabel(data?.telegram_state ?? "starting")}`}
            className={`absolute -right-0.5 -bottom-0.5 h-2 w-2 rounded-full ring-1 ring-[var(--bg-surface)] ${telegramDotClass(data?.telegram_state ?? "starting")}`}
          />
        </div>
        <span className="truncate text-[13px] font-semibold text-[var(--text-primary)]">
          {data?.bot_username ? `@${data.bot_username}` : "Feedback Hub"}
        </span>
      </div>

      <div className="flex shrink-0 items-center gap-2">
        {/* Helium Bridge inline status indicator */}
        <span
          title={
            data?.bridge_alive
              ? "Antigravity Sidecar подключён и разбирает тикеты на Helium"
              : "Откройте Antigravity IDE, чтобы запустить авторазбор Helium"
          }
          className={`flex items-center gap-1.5 text-[11px] font-medium ${
            data?.bridge_alive
              ? "text-[var(--status-ok)]"
              : "text-[var(--status-warn)]"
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
          className="text-[11px] font-medium text-[var(--text-secondary)] tabular"
        >
          {data ? `${data.daily_triage_count}/${data.daily_triage_limit}` : "—"}
        </span>

        <button
          type="button"
          onClick={onRefresh}
          disabled={refreshing}
          title="Обновить чаты и участников"
          aria-label="Обновить чаты и участников"
          className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)] disabled:opacity-50"
        >
          <RefreshCw
            size={14}
            strokeWidth={1.75}
            className={refreshing ? "animate-spin" : ""}
          />
        </button>

        <button
          type="button"
          onClick={onAddProject}
          title="Добавить проект"
          aria-label="Добавить проект"
          className="flex h-7 w-7 items-center justify-center rounded-md bg-[var(--accent-soft)] text-[var(--accent)] hover:bg-[var(--accent)] hover:text-[oklch(0.145_0.004_260)]"
        >
          <Plus size={15} strokeWidth={1.75} />
        </button>
      </div>
    </header>
  );
}

interface OwnerClaimBannerProps {
  claimCode: string;
  copiedClaim: boolean;
  onCopy: (code: string) => void;
}

function OwnerClaimBanner({
  claimCode,
  copiedClaim,
  onCopy,
}: OwnerClaimBannerProps) {
  return (
    <div className="flex shrink-0 items-center justify-between gap-2 border-b border-[var(--border-default)] bg-[var(--accent-soft)] px-3.5 py-2 text-[12px] text-[var(--text-primary)]">
      <div className="flex min-w-0 items-center gap-2">
        <KeyRound
          size={14}
          strokeWidth={1.75}
          className="shrink-0 text-[var(--accent)]"
        />
        <span className="truncate">
          Назначьте владельца: отправьте боту{" "}
          <code className="font-semibold text-[var(--accent)] tabular">
            /claim {claimCode}
          </code>
        </span>
      </div>
      <button
        type="button"
        onClick={() => onCopy(claimCode)}
        className="flex h-6 shrink-0 items-center gap-1 rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 text-[11px] font-medium text-[var(--text-primary)]"
      >
        {copiedClaim ? (
          <Check size={11} strokeWidth={1.75} />
        ) : (
          <Copy size={11} strokeWidth={1.75} />
        )}
        {copiedClaim ? "Готово" : "Копия"}
      </button>
    </div>
  );
}

interface AppFooterProps {
  versionInfo: DashboardDto["version_info"] | undefined;
  copiedVersion: boolean;
  updateInfo: UpdateCheckResultDto | null;
  checkingUpdate: boolean;
  upToDateFlash: boolean;
  onCopyVersion: () => void;
  onOpenUpdate: () => void;
  onManualUpdateCheck: () => void;
}

function AppFooter({
  versionInfo,
  copiedVersion,
  updateInfo,
  checkingUpdate,
  upToDateFlash,
  onCopyVersion,
  onOpenUpdate,
  onManualUpdateCheck,
}: AppFooterProps) {
  return (
    <footer className="flex h-8 shrink-0 items-center justify-between border-t border-[var(--border-default)] bg-[var(--bg-surface)] px-3.5 text-[11px] text-[var(--text-muted)]">
      <button
        type="button"
        onClick={onCopyVersion}
        title={
          versionInfo
            ? `Сборка ${versionInfo.git_sha} · ${versionInfo.built_at} (нажмите, чтобы скопировать)`
            : "Версия приложения"
        }
        className="flex items-center gap-1 rounded px-1 py-0.5 text-[var(--text-muted)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-secondary)] tabular"
      >
        {copiedVersion ? (
          <>
            <Check
              size={11}
              strokeWidth={1.75}
              className="text-[var(--status-ok)]"
            />
            <span className="text-[var(--status-ok)]">Скопировано</span>
          </>
        ) : (
          <span>{versionInfo ? `v${versionInfo.version}` : "—"}</span>
        )}
      </button>

      {updateInfo?.available && updateInfo.latest_version ? (
        <button
          type="button"
          onClick={onOpenUpdate}
          className="flex items-center gap-1 rounded px-1.5 py-0.5 font-medium text-[var(--accent)] hover:bg-[var(--accent-soft)] tabular"
        >
          <Download size={11} strokeWidth={1.75} />
          Обновление {updateInfo.latest_version}
        </button>
      ) : (
        <button
          type="button"
          disabled={checkingUpdate}
          onClick={onManualUpdateCheck}
          className="flex items-center gap-1 rounded px-1 py-0.5 text-[var(--text-muted)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-secondary)] disabled:opacity-50"
        >
          {upToDateFlash ? (
            <>
              <Check
                size={11}
                strokeWidth={1.75}
                className="text-[var(--status-ok)]"
              />
              <span className="text-[var(--status-ok)]">
                Последняя версия
              </span>
            </>
          ) : checkingUpdate ? (
            "Проверяю…"
          ) : (
            "Проверить обновления"
          )}
        </button>
      )}
    </footer>
  );
}

function EmptyProjectsState({ onAddProject }: { onAddProject: () => void }) {
  return (
    <div className="flex h-full flex-col items-center justify-center px-6 text-center">
      <p className="text-[14px] font-semibold text-[var(--text-primary)]">
        Проекты ещё не подключены
      </p>
      <p className="mt-1.5 text-[13px] text-[var(--text-secondary)]">
        Добавьте папку проекта, затем отправьте{" "}
        <code className="rounded bg-[var(--bg-subtle)] px-1 py-0.5 text-[12px] text-[var(--accent)]">
          /bind &lt;slug&gt;
        </code>{" "}
        в нужном Telegram-чате.
      </p>
      <button
        type="button"
        onClick={onAddProject}
        className="mt-4 flex h-8 items-center gap-1.5 rounded-md bg-[var(--accent)] px-3.5 text-[12px] font-semibold text-[oklch(0.145_0.004_260)]"
      >
        <Plus size={14} strokeWidth={1.75} />
        Подключить проект
      </button>
    </div>
  );
}

export function App() {
  const [data, setData] = useState<DashboardDto | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [addOpen, setAddOpen] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [copiedClaim, copyClaim] = useCopyFlash(1500);
  const [copiedVersion, copyVersion] = useCopyFlash(1500);

  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResultDto | null>(null);
  const [updateOpen, setUpdateOpen] = useState(false);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [upToDateFlash, setUpToDateFlash] = useState(false);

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

  // UPD-04 + UPD-07: automatic update check once on launch (throttled >= 6h, silent on offline).
  useEffect(() => {
    if (!shouldRunAutoUpdateCheck()) return;
    recordAutoUpdateCheckNow();
    void invoke<UpdateCheckResultDto>("check_updates")
      .then((res) => {
        if (res.available) {
          setUpdateInfo(res);
          if (shouldShowAutoUpdateDialog(res)) {
            setUpdateOpen(true);
          }
        }
      })
      .catch((err) => {
        // UPD-07: never surface network errors on automatic background update checks.
        console.debug("Auto update check skipped:", err);
      });
  }, []);

  function copyClaimCommand(code: string) {
    return copyClaim(`/claim ${code}`);
  }

  function copyVersionStamp() {
    const ver = data?.version_info;
    if (!ver) return Promise.resolve();
    return copyVersion(
      `Feedback Hub v${ver.version} (${ver.git_sha}) · Windows`,
    );
  }

  // UPD-04: manual check always ignores skipped_version & snooze_until.
  async function handleManualUpdateCheck() {
    setCheckingUpdate(true);
    try {
      const res = await invoke<UpdateCheckResultDto>("check_updates");
      if (res.available && res.latest_version) {
        setUpdateInfo(res);
        setUpdateOpen(true);
      } else if (res.offline) {
        setLoadError("Не удалось проверить обновления: нет подключения к сети.");
      } else {
        setUpToDateFlash(true);
        window.setTimeout(() => setUpToDateFlash(false), 1500);
      }
    } catch (err) {
      setLoadError(String(err));
    } finally {
      setCheckingUpdate(false);
    }
  }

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
      <AppHeader
        data={data}
        refreshing={refreshing}
        onRefresh={() => void handleRefresh()}
        onAddProject={() => setAddOpen(true)}
      />

      {data?.claim_code && (
        <OwnerClaimBanner
          claimCode={data.claim_code}
          copiedClaim={copiedClaim}
          onCopy={(code) => void copyClaimCommand(code)}
        />
      )}

      {/* Unified Error Banner (DS-17.4) */}
      {(data?.last_error || loadError) && (
        <ErrorBanner
          message={data?.last_error ?? loadError ?? ""}
          onRetry={() => void handleRefresh()}
        />
      )}

      {/* Main Scrollable Project List */}
      <main className="tray-scroll flex-1">
        {data && data.projects.length === 0 ? (
          <EmptyProjectsState onAddProject={() => setAddOpen(true)} />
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

      <AppFooter
        versionInfo={data?.version_info}
        copiedVersion={copiedVersion}
        updateInfo={updateInfo}
        checkingUpdate={checkingUpdate}
        upToDateFlash={upToDateFlash}
        onCopyVersion={() => void copyVersionStamp()}
        onOpenUpdate={() => setUpdateOpen(true)}
        onManualUpdateCheck={() => void handleManualUpdateCheck()}
      />

      <AddProjectDialog
        open={addOpen}
        onClose={() => setAddOpen(false)}
        onCreated={loadDashboard}
      />

      <UpdateDialog
        open={updateOpen}
        update={updateInfo}
        onClose={() => setUpdateOpen(false)}
      />
    </div>
  );
}

export default App;
