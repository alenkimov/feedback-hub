const RU_PLURAL_RULES = new Intl.PluralRules("ru-RU");

export function pluralRu(
  count: number,
  forms: { one: string; few: string; many: string },
): string {
  const cat = RU_PLURAL_RULES.select(Math.abs(count));
  if (cat === "one") return forms.one;
  if (cat === "few") return forms.few;
  return forms.many;
}

export function formatMembersCount(count: number): string {
  return `${count} ${pluralRu(count, {
    one: "участник",
    few: "участника",
    many: "участников",
  })}`;
}

export function formatTicketsCount(count: number): string {
  return `${count} ${pluralRu(count, {
    one: "тикет",
    few: "тикета",
    many: "тикетов",
  })}`;
}

export function kindLabel(kind: string): string {
  switch (kind) {
    case "bug":
      return "Баг";
    case "idea":
      return "Идея";
    case "ux":
      return "UX";
    default:
      return "Запрос";
  }
}

export function statusLabel(status: string): string {
  switch (status) {
    case "ready":
      return "Готов";
    case "pending_triage":
      return "На разборе";
    case "needs_info":
      return "Уточнение";
    case "in_progress":
      return "В работе";
    case "done":
      return "Готово";
    case "rejected":
      return "Отклонён";
    default:
      return "Открыт";
  }
}

export function roleLabel(role: string): string | null {
  switch (role) {
    case "creator":
      return "Создатель";
    case "admin":
      return "Админ";
    default:
      return null;
  }
}

export function telegramStateLabel(state: string): string {
  switch (state) {
    case "connected":
      return "На связи";
    case "starting":
      return "Запуск";
    case "reconnecting":
      return "Переподключение";
    case "no_token":
      return "Нет токена";
    case "conflict":
      return "Конфликт бота";
    case "auth_error":
      return "Ошибка токена";
    case "config_error":
      return "Ошибка настроек";
    default:
      return "Офлайн";
  }
}

export function initialsFromTitle(title: string): string {
  const parts = title
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  if (parts.length === 0) return "Ч";
  if (parts.length === 1) return parts[0].slice(0, 2).toUpperCase();
  return `${parts[0][0] ?? ""}${parts[1][0] ?? ""}`.toUpperCase();
}

export function formatShortAuthor(
  authorDisplay: string,
  username: string | null,
  tgId: number | null,
): string {
  if (username && tgId !== null) {
    const clean = username.replace(/^@/, "");
    return `@${clean} · id: ${tgId}`;
  }
  if (tgId !== null) {
    const baseName = authorDisplay.split("(")[0]?.trim() || "Автор";
    return `${baseName} · id: ${tgId}`;
  }
  return authorDisplay;
}

export function formatSyncTime(iso: string | null): string {
  if (!iso) return "—";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "—";
  return new Intl.DateTimeFormat("ru-RU", {
    hour: "2-digit",
    minute: "2-digit",
  }).format(date);
}
