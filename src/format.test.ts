import assert from "node:assert/strict";
import { beforeEach, describe, it } from "node:test";
import {
  isNewerCalver,
  parseCalverTuple,
  shouldShowAutoUpdateDialog,
  STORAGE_SKIPPED_KEY,
  STORAGE_SNOOZE_UNTIL_KEY,
} from "./calver.ts";
import {
  formatMembersCount,
  formatShortAuthor,
  formatTicketsCount,
  initialsFromTitle,
  kindLabel,
  pluralRu,
  statusLabel,
} from "./format.ts";
import type { UpdateCheckResultDto } from "./types.ts";

function installMockStorage() {
  const store = new Map<string, string>();
  (globalThis as Record<string, unknown>).window = {
    localStorage: {
      getItem: (key: string) => store.get(key) ?? null,
      setItem: (key: string, value: string) => {
        store.set(key, value);
      },
      removeItem: (key: string) => {
        store.delete(key);
      },
      clear: () => {
        store.clear();
      },
    },
  };
  return store;
}

describe("format.ts", () => {
  it("formats Russian CLDR plurals accurately", () => {
    assert.equal(formatMembersCount(0), "0 участников");
    assert.equal(formatMembersCount(1), "1 участник");
    assert.equal(formatMembersCount(2), "2 участника");
    assert.equal(formatMembersCount(5), "5 участников");
    assert.equal(formatMembersCount(11), "11 участников");
    assert.equal(formatMembersCount(21), "21 участник");
    assert.equal(formatTicketsCount(22), "22 тикета");
    assert.equal(
      pluralRu(14, { one: "день", few: "дня", many: "дней" }),
      "дней",
    );
  });

  it("extracts initials safely for empty, single, and multi-word titles", () => {
    assert.equal(initialsFromTitle("   "), "Ч");
    assert.equal(initialsFromTitle("hm"), "HM");
    assert.equal(initialsFromTitle("Home Music Chat"), "HM");
  });

  it("formats authors with and without username/tgId", () => {
    assert.equal(
      formatShortAuthor("Иван", "@ivan_dev", 41829301),
      "@ivan_dev · id: 41829301",
    );
    assert.equal(
      formatShortAuthor("Иван (old)", null, 41829301),
      "Иван · id: 41829301",
    );
    assert.equal(formatShortAuthor("Legacy User", null, null), "Legacy User");
  });

  it("maps kind and status labels", () => {
    assert.equal(kindLabel("bug"), "Баг");
    assert.equal(kindLabel("unknown"), "Запрос");
    assert.equal(statusLabel("pending_triage"), "На разборе");
    assert.equal(statusLabel("other"), "Открыт");
  });
});

describe("calver.ts", () => {
  let storage: Map<string, string>;

  beforeEach(() => {
    storage = installMockStorage();
  });

  it("parses and compares CalVer versions numerically", () => {
    assert.deepEqual(parseCalverTuple("v2026.12.10"), [2026, 12, 10]);
    assert.equal(parseCalverTuple("2026.13.1"), null);
    assert.equal(isNewerCalver("2026.12.10", "2026.12.2"), true);
    assert.equal(isNewerCalver("2026.12.2", "2026.12.10"), false);
    assert.equal(isNewerCalver("2027.1.0", "2026.12.99"), true);
  });

  it("enforces urgency, skip, and snooze rules in shouldShowAutoUpdateDialog", () => {
    const base: UpdateCheckResultDto = {
      current_version: "2026.12.1",
      available: true,
      offline: false,
      latest_version: "2026.12.2",
      urgency: "normal",
      title_ru: null,
      release_notes_ru: [],
      technical_notes: null,
      download_url: null,
      sha256: null,
      size_bytes: null,
      published_at: null,
    };
    assert.equal(shouldShowAutoUpdateDialog(base), true);
    assert.equal(
      shouldShowAutoUpdateDialog({ ...base, urgency: "silent" }),
      false,
    );

    storage.set(STORAGE_SKIPPED_KEY, "2026.12.2");
    assert.equal(shouldShowAutoUpdateDialog(base), false);
    assert.equal(
      shouldShowAutoUpdateDialog({ ...base, urgency: "critical" }),
      true,
    );

    storage.delete(STORAGE_SKIPPED_KEY);
    storage.set(STORAGE_SNOOZE_UNTIL_KEY, String(Date.now() + 60_000));
    assert.equal(shouldShowAutoUpdateDialog(base), false);
  });
});
