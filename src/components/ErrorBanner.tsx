import { AlertTriangle, RotateCw } from "lucide-react";

interface ErrorBannerProps {
  message: string;
  onRetry?: () => void;
}

export function ErrorBanner({ message, onRetry }: ErrorBannerProps) {
  return (
    <div
      role="alert"
      className="flex shrink-0 items-center justify-between gap-2 border-b border-[var(--border-default)] bg-[var(--status-danger-soft)] px-3.5 py-2 text-[12px] text-[var(--status-danger)]"
    >
      <div className="flex min-w-0 items-center gap-2">
        <AlertTriangle size={14} strokeWidth={1.75} className="shrink-0" />
        <span className="truncate">{message}</span>
      </div>
      {onRetry && (
        <button
          type="button"
          onClick={onRetry}
          className="flex h-6 shrink-0 items-center gap-1 rounded border border-[var(--status-danger)] px-2 text-[11px] font-medium text-[var(--status-danger)] hover:bg-[var(--bg-surface)]"
        >
          <RotateCw size={11} strokeWidth={1.75} />
          Повторить
        </button>
      )}
    </div>
  );
}

interface InlineCardErrorProps {
  message: string;
}

export function InlineCardError({ message }: InlineCardErrorProps) {
  return (
    <p
      role="alert"
      className="rounded-md bg-[var(--status-danger-soft)] px-2.5 py-1.5 text-[12px] text-[var(--status-danger)]"
    >
      {message}
    </p>
  );
}
