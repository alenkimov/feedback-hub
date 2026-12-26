export interface MemberDto {
  tg_id: number;
  username: string | null;
  full_name: string;
  role: string;
  avatar_data_uri: string | null;
  last_seen_at: string;
}

export interface TicketDto {
  id: string;
  kind: string;
  status: string;
  area: string;
  title: string;
  summary_ru: string | null;
  author_display: string;
  author_tg_id: number | null;
  author_username: string | null;
  attachment_count: number;
  created_at: string;
}

export interface ChatDto {
  chat_id: number;
  title: string;
  member_count: number;
  known_count: number;
  avatar_data_uri: string | null;
  members: MemberDto[];
}

export interface ProjectCardDto {
  slug: string;
  name: string;
  prefix: string;
  root_path: string;
  queue_md_path: string;
  open_count: number;
  ready_count: number;
  pending_count: number;
  in_progress_count: number;
  chat: ChatDto | null;
  tickets: TicketDto[];
  trashed_tickets: TicketDto[];
}

export interface VersionInfoDto {
  app: string;
  version: string;
  git_sha: string;
  built_at: string;
  contract_version: number;
  modules: Record<string, string>;
}

export interface UpdateCheckResultDto {
  current_version: string;
  available: boolean;
  offline: boolean;
  latest_version: string | null;
  urgency: "silent" | "normal" | "critical" | string;
  title_ru: string | null;
  release_notes_ru: string[];
  technical_notes: string | null;
  download_url: string | null;
  sha256: string | null;
  size_bytes: number | null;
  published_at: string | null;
}

export interface DashboardDto {
  bot_username: string | null;
  telegram_state: string;
  last_error: string | null;
  last_sync_at: string | null;
  bridge_alive: boolean;
  daily_triage_count: number;
  daily_triage_limit: number;
  autostart_enabled: boolean;
  owner_locked: boolean;
  claim_code: string | null;
  version_info: VersionInfoDto;
  projects: ProjectCardDto[];
}

export interface ProjectSuggestionDto {
  name: string;
  slug: string;
  prefix: string;
  backlog_rel_path: string;
}

export interface AddProjectRequest {
  slug: string;
  name: string;
  prefix: string;
  root_path: string;
  backlog_rel_path: string;
  areas_csv: string;
  chat_id: number | null;
}
