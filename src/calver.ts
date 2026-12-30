import type { UpdateCheckResultDto } from "./types.ts";

export const STORAGE_SKIPPED_KEY = "feedback_hub.skipped_version";
export const STORAGE_SNOOZE_UNTIL_KEY = "feedback_hub.update_snooze_until";
export const STORAGE_LAST_CHECK_KEY = "feedback_hub.last_update_check_at";
export const SNOOZE_MS = 24 * 60 * 60 * 1000;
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
