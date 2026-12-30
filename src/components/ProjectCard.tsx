import { invoke } from "@tauri-apps/api/core";
import {
  Check,
  ChevronRight,
  Copy,
  FileText,
  FolderOpen,
  Paperclip,
  Trash2,
  Users,
} from "lucide-react";
import { useState } from "react";
import {
  formatMembersCount,
  formatShortAuthor,
  formatTicketsCount,
  initialsFromTitle,
  kindLabel,
  roleLabel,
  statusLabel,
} from "../format";
import { useCopyFlash } from "../hooks";
import type { ChatDto, MemberDto, ProjectCardDto, TicketDto } from "../types";
import { InlineCardError } from "./ErrorBanner";
import { TrashSection } from "./TrashSection";

interface ProjectCardProps {
  project: ProjectCardDto;
  onChanged: () => Promise<void>;
}

const DEFAULT_VISIBLE_TICKETS = 6;

function kindBadgeClasses(kind: string): string {
  switch (kind) {
    case "bug":
      return "bg-[var(--status-danger-soft)] text-[var(--status-danger)]";
    case "idea":
      return "bg-[var(--accent-soft)] text-[var(--accent)]";
    case "ux":
      return "bg-[var(--status-ok-soft)] text-[var(--status-ok)]";
    default:
      return "bg-[var(--bg-subtle)] text-[var(--text-secondary)]";
  }
}

function statusDotColor(status: string): string {
  switch (status) {
    case "ready":
      return "bg-[var(--status-ok)]";
    case "in_progress":
      return "bg-[var(--accent)]";
    case "needs_info":
      return "bg-[var(--status-warn)]";
    default:
      return "bg-[var(--text-muted)]";
  }
}

function ChatMemberRow({ member }: { member: MemberDto }) {
  const roleText = roleLabel(member.role);
  return (
    <li className="flex items-center justify-between gap-2 rounded-md bg-[var(--bg-canvas)] px-2 py-1.5">
      <div className="flex min-w-0 items-center gap-2">
        {member.avatar_data_uri ? (
          <img
            src={member.avatar_data_uri}
            alt={member.full_name}
            data-avatar="member"
            className="h-6 w-6 shrink-0 rounded-full object-cover"
          />
        ) : (
          <div
            data-avatar="member-fallback"
            className="flex h-6 w-6 shrink-0 items-center justify-center rounded-full bg-[var(--bg-subtle)] text-[11px] font-medium text-[var(--text-secondary)]"
          >
            {initialsFromTitle(member.full_name)}
          </div>
        )}
        <div className="min-w-0">
          <div className="flex items-center gap-1.5">
            <span className="truncate text-[12px] font-medium text-[var(--text-primary)]">
              {member.full_name}
            </span>
            {roleText && (
              <span className="shrink-0 rounded bg-[var(--bg-subtle)] px-1.5 py-0.2 text-[11px] text-[var(--accent)]">
                {roleText}
              </span>
            )}
          </div>
          <div className="truncate text-[11px] text-[var(--text-muted)] tabular">
            {member.username ? `@${member.username} · ` : ""}id: {member.tg_id}
          </div>
        </div>
      </div>
    </li>
  );
}

interface ChatRosterSectionProps {
  slug: string;
  chat: ChatDto | null;
  copiedBind: boolean;
  onCopyBind: () => void;
}

function ChatRosterSection({
  slug,
  chat,
  copiedBind,
  onCopyBind,
}: ChatRosterSectionProps) {
  if (!chat) {
    return (
      <div className="border-t border-[var(--border-default)] px-3.5 py-2.5">
        <div className="flex items-center justify-between gap-2 rounded-md bg-[var(--bg-canvas)] px-2.5 py-2 text-[12px] text-[var(--text-secondary)]">
          <span className="min-w-0">
            Чат не привязан. Отправьте в группе{" "}
            <code className="rounded bg-[var(--bg-subtle)] px-1 py-0.5 text-[11px] text-[var(--accent)]">
              /bind {slug}
            </code>
          </span>
          <button
            type="button"
            onClick={onCopyBind}
            title="Скопировать команду /bind"
            aria-label="Скопировать команду /bind"
            className="flex h-7 shrink-0 items-center gap-1 rounded-md border border-[var(--border-default)] bg-[var(--bg-subtle)] px-2 text-[11px] font-medium text-[var(--text-primary)] hover:border-[var(--border-strong)]"
          >
            {copiedBind ? (
              <Check size={12} strokeWidth={1.75} />
            ) : (
              <Copy size={12} strokeWidth={1.75} />
            )}
            {copiedBind ? "Скопировано" : "Копия"}
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="border-t border-[var(--border-default)] px-3.5 py-2.5">
      <details className="roster-details">
        <summary className="flex items-center justify-between gap-2.5 rounded-md py-0.5">
          <div className="flex min-w-0 items-center gap-2.5">
            {chat.avatar_data_uri ? (
              <img
                src={chat.avatar_data_uri}
                alt={chat.title}
                data-avatar="chat"
                className="h-9 w-9 shrink-0 rounded-full border border-[var(--border-default)] object-cover"
              />
            ) : (
              <div
                data-avatar="chat-fallback"
                className="flex h-9 w-9 shrink-0 items-center justify-center rounded-full border border-[var(--border-default)] bg-[var(--bg-subtle)] text-[12px] font-semibold text-[var(--accent)]"
              >
                {initialsFromTitle(chat.title)}
              </div>
            )}
            <div className="min-w-0">
              <div className="truncate text-[13px] font-medium text-[var(--text-primary)]">
                {chat.title}
              </div>
              <div className="text-[11px] text-[var(--text-muted)] tabular">
                ID чата: {chat.chat_id}
              </div>
            </div>
          </div>

          <div className="flex shrink-0 items-center gap-1.5 rounded-md border border-[var(--border-default)] bg-[var(--bg-canvas)] px-2 py-1 text-[11px] font-medium text-[var(--text-secondary)] tabular">
            <Users
              size={12}
              strokeWidth={1.75}
              className="text-[var(--text-muted)]"
            />
            <span>
              {chat.known_count} из {chat.member_count}
            </span>
            <ChevronRight
              size={12}
              strokeWidth={1.75}
              className="roster-chevron text-[var(--text-muted)]"
            />
          </div>
        </summary>

        <div className="mt-2.5 border-t border-[var(--border-default)] pt-2">
          <div className="mb-1.5 flex items-center justify-between text-[11px] text-[var(--text-muted)]">
            <span>Участники чата ({formatMembersCount(chat.member_count)})</span>
            <span className="tabular">Известно: {chat.known_count}</span>
          </div>

          {chat.members.length === 0 ? (
            <p className="py-1.5 text-[12px] text-[var(--text-muted)]">
              Нажмите «Обновить чаты» или дождитесь сообщений в группе — список
              пополняется автоматически.
            </p>
          ) : (
            <ul className="space-y-1.5">
              {chat.members.map((m) => (
                <ChatMemberRow key={m.tg_id} member={m} />
              ))}
            </ul>
          )}
        </div>
      </details>
    </div>
  );
}

interface TicketRowItemProps {
  ticket: TicketDto;
  trashing: boolean;
  onTrash: (ticketId: string) => void;
}

function TicketRowItem({ ticket, trashing, onTrash }: TicketRowItemProps) {
  return (
    <li className="py-2">
      <div className="flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5">
          <span className="shrink-0 text-[12px] font-semibold text-[var(--text-primary)] tabular">
            #{ticket.id}
          </span>
          <span
            className={`shrink-0 rounded px-1.5 py-0.5 text-[11px] font-medium ${kindBadgeClasses(ticket.kind)}`}
          >
            {kindLabel(ticket.kind)}
          </span>
          <span className="flex items-center gap-1 text-[11px] text-[var(--text-muted)]">
            <span
              className={`inline-block h-1.5 w-1.5 rounded-full ${statusDotColor(ticket.status)}`}
            />
            {statusLabel(ticket.status)}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {ticket.attachment_count > 0 && (
            <span
              title={`Файлов во вложении: ${ticket.attachment_count}`}
              className="flex items-center gap-1 text-[11px] text-[var(--text-secondary)] tabular"
            >
              <Paperclip size={11} strokeWidth={1.75} />
              {ticket.attachment_count}
            </span>
          )}
          <button
            type="button"
            disabled={trashing}
            onClick={() => onTrash(ticket.id)}
            title="Переместить в корзину"
            aria-label={`Переместить тикет #${ticket.id} в корзину`}
            className="flex h-6 w-6 items-center justify-center rounded text-[var(--text-muted)] hover:bg-[var(--status-danger-soft)] hover:text-[var(--status-danger)] disabled:opacity-40"
          >
            <Trash2 size={12} strokeWidth={1.75} />
          </button>
        </div>
      </div>

      <p className="mt-1 line-clamp-2 text-[13px] font-medium text-[var(--text-primary)]">
        {ticket.title}
      </p>

      {ticket.summary_ru && (
        <p className="mt-0.5 line-clamp-2 text-[12px] text-[var(--text-secondary)]">
          {ticket.summary_ru}
        </p>
      )}

      <div className="mt-1.5 truncate text-[11px] text-[var(--text-muted)] tabular">
        Автор:{" "}
        <span className="text-[var(--text-secondary)]">
          {formatShortAuthor(
            ticket.author_display,
            ticket.author_username,
            ticket.author_tg_id,
          )}
        </span>
      </div>
    </li>
  );
}

export function ProjectCard({ project, onChanged }: ProjectCardProps) {
  const [showAllTickets, setShowAllTickets] = useState(false);
  const [copiedBind, copyBind] = useCopyFlash(1600);
  const [trashingId, setTrashingId] = useState<string | null>(null);
  const [cardError, setCardError] = useState<string | null>(null);

  async function handleTrashTicket(ticketId: string) {
    setTrashingId(ticketId);
    setCardError(null);
    try {
      await invoke("trash_ticket", { slug: project.slug, ticketId });
      await onChanged();
    } catch (err) {
      setCardError(String(err));
    } finally {
      setTrashingId(null);
    }
  }

  function copyBindCommand() {
    return copyBind(`/bind ${project.slug}`);
  }

  const visibleTickets = showAllTickets
    ? project.tickets
    : project.tickets.slice(0, DEFAULT_VISIBLE_TICKETS);
  const hiddenCount = Math.max(0, project.tickets.length - visibleTickets.length);

  async function openPath(target: string) {
    setCardError(null);
    try {
      await invoke("open_local_path", { path: target });
    } catch (err) {
      setCardError(String(err));
    }
  }

  return (
    <section
      aria-label={`Проект ${project.name}`}
      className="border-b border-[var(--border-default)] bg-[var(--bg-surface)]"
    >
      {/* Project Header */}
      <div className="flex items-center justify-between gap-2 px-3.5 pt-3 pb-2.5">
        <div className="flex min-w-0 items-center gap-2">
          <h2 className="truncate text-[14px] font-semibold text-[var(--text-primary)]">
            {project.name}
          </h2>
          <span className="shrink-0 font-mono text-[12px] text-[var(--text-muted)] tabular">
            #{project.prefix}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1">
          <span className="mr-1 text-[12px] font-medium text-[var(--text-secondary)] tabular">
            {project.open_count > 0
              ? `Открыто: ${project.open_count}`
              : "Очередь пуста"}
          </span>
          <button
            type="button"
            onClick={() => openPath(project.queue_md_path)}
            title="Открыть QUEUE.md"
            aria-label={`Открыть QUEUE.md проекта ${project.name}`}
            className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
          >
            <FileText size={14} strokeWidth={1.75} />
          </button>
          <button
            type="button"
            onClick={() => openPath(project.root_path)}
            title="Открыть папку проекта"
            aria-label={`Открыть папку проекта ${project.name}`}
            className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
          >
            <FolderOpen size={14} strokeWidth={1.75} />
          </button>
        </div>
      </div>

      <ChatRosterSection
        slug={project.slug}
        chat={project.chat}
        copiedBind={copiedBind}
        onCopyBind={() => void copyBindCommand()}
      />

      {/* Recent Open Tickets */}
      <div className="border-t border-[var(--border-default)] px-3.5 py-2.5">
        <div className="mb-2 flex items-center justify-between text-[11px] text-[var(--text-muted)]">
          <span>
            Лента тикетов ({formatTicketsCount(project.open_count)})
          </span>
          {project.ready_count > 0 && (
            <span className="text-[var(--status-ok)] tabular">
              Готово к разбору: {project.ready_count}
            </span>
          )}
        </div>

        {project.tickets.length === 0 ? (
          <p className="py-2 text-[12px] text-[var(--text-muted)]">
            Открытых багов и идей пока нет.
          </p>
        ) : (
          <ul className="divide-y divide-[var(--border-default)] border-t border-[var(--border-default)]">
            {visibleTickets.map((t) => (
              <TicketRowItem
                key={t.id}
                ticket={t}
                trashing={trashingId === t.id}
                onTrash={(id) => void handleTrashTicket(id)}
              />
            ))}
          </ul>
        )}

        {hiddenCount > 0 && (
          <button
            type="button"
            onClick={() => setShowAllTickets(true)}
            className="mt-2 w-full rounded-md border border-[var(--border-default)] bg-[var(--bg-canvas)] py-1.5 text-[12px] font-medium text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] tabular"
          >
            Показать ещё {formatTicketsCount(hiddenCount)}
          </button>
        )}

        {showAllTickets && project.tickets.length > DEFAULT_VISIBLE_TICKETS && (
          <button
            type="button"
            onClick={() => setShowAllTickets(false)}
            className="mt-2 w-full rounded-md border border-[var(--border-default)] bg-[var(--bg-canvas)] py-1.5 text-[12px] font-medium text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
          >
            Свернуть список
          </button>
        )}
      </div>

      {/* Collapsible Trash Bin (shown only when non-empty) */}
      <TrashSection
        slug={project.slug}
        items={project.trashed_tickets}
        onChanged={onChanged}
      />

      {cardError && (
        <div className="border-t border-[var(--border-default)] px-3.5 py-2">
          <InlineCardError message={cardError} />
        </div>
      )}
    </section>
  );
}
