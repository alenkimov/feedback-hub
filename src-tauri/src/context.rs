use crate::config::{scrub_sensitive, ProjectConfig};
use crate::store::truncate_chars;
use serde::Serialize;
use std::collections::HashSet;
use std::fs;

pub const MAX_BASE_CONTEXT_CHARS: usize = 1_800;
pub const MAX_TOPIC_SNIPPET_CHARS: usize = 600;
pub const MAX_TOPIC_SNIPPETS: usize = 2;
pub const MAX_BACKLOG_DIGEST_CHARS: usize = 2_500;

const MAX_GRAVEYARD_DIGEST_CHARS: usize = 1_100;
const MAX_DIGEST_BULLET_CHARS: usize = 140;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TopicSnippet {
    pub triggers: Vec<String>,
    pub content: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ProjectContextBundle {
    pub project_context: String,
    pub topic_snippets: Vec<TopicSnippet>,
    pub backlog_digest: String,
}

#[derive(Debug, Clone)]
struct RawSnippet {
    level: usize,
    triggers: Vec<String>,
    lines: Vec<String>,
}

/// Parse `FEEDBACK_CONTEXT.md` into a compact base context and up to `MAX_TOPIC_SNIPPETS`
/// trigger-matched mini-Lorebook sections (`## [tag1, tag2]` or `### [tag1, tag2]`).
pub fn parse_project_context(
    raw: &str,
    ticket_kind: &str,
    ticket_text: &str,
) -> (String, Vec<TopicSnippet>) {
    let mut base_lines: Vec<String> = Vec::new();
    let mut snippets: Vec<RawSnippet> = Vec::new();
    let mut active_snippet: Option<RawSnippet> = None;
    let mut in_code_fence = false;

    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            in_code_fence = !in_code_fence;
            push_context_line(&mut base_lines, &mut active_snippet, raw_line);
            continue;
        }

        if !in_code_fence {
            if let Some((level, title)) = parse_markdown_heading(trimmed) {
                if matches!(level, 2 | 3) {
                    if let Some(triggers) = parse_bracket_triggers(title) {
                        if let Some(prev) = active_snippet.take() {
                            snippets.push(prev);
                        }
                        active_snippet = Some(RawSnippet {
                            level,
                            triggers,
                            lines: Vec::new(),
                        });
                        continue;
                    }
                }
                if let Some(ref cur) = active_snippet {
                    if level <= cur.level {
                        if let Some(prev) = active_snippet.take() {
                            snippets.push(prev);
                        }
                    }
                }
            }
        }

        push_context_line(&mut base_lines, &mut active_snippet, raw_line);
    }

    if let Some(last) = active_snippet.take() {
        snippets.push(last);
    }

    let base_clean = collapse_blank_lines(&base_lines.join("\n"));
    let project_context = truncate_chars(&scrub_sensitive(&base_clean), MAX_BASE_CONTEXT_CHARS);

    let matched = select_topic_snippets(&snippets, ticket_kind, ticket_text);
    (project_context, matched)
}

fn push_context_line(
    base_lines: &mut Vec<String>,
    active_snippet: &mut Option<RawSnippet>,
    line: &str,
) {
    if let Some(snippet) = active_snippet.as_mut() {
        snippet.lines.push(line.to_string());
    } else {
        base_lines.push(line.to_string());
    }
}

fn parse_markdown_heading(trimmed: &str) -> Option<(usize, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &trimmed[hashes..];
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some((hashes, rest.trim()))
}

fn parse_bracket_triggers(title: &str) -> Option<Vec<String>> {
    let inner = title.strip_prefix('[')?.strip_suffix(']')?;
    let triggers: Vec<String> = inner
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if triggers.is_empty() {
        None
    } else {
        Some(triggers)
    }
}

fn select_topic_snippets(
    snippets: &[RawSnippet],
    ticket_kind: &str,
    ticket_text: &str,
) -> Vec<TopicSnippet> {
    let kind_lc = ticket_kind.trim().to_lowercase();
    let text_lc = ticket_text.to_lowercase();
    let words: HashSet<String> = text_lc
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();

    let mut scored: Vec<(usize, usize, TopicSnippet)> = snippets
        .iter()
        .enumerate()
        .filter_map(|(idx, raw)| {
            let body = collapse_blank_lines(&raw.lines.join("\n"));
            if body.is_empty() {
                return None;
            }
            let hits = raw
                .triggers
                .iter()
                .filter(|trig| trigger_matches(trig, &kind_lc, &text_lc, &words))
                .count();
            if hits == 0 {
                return None;
            }
            let content = truncate_chars(&scrub_sensitive(&body), MAX_TOPIC_SNIPPET_CHARS);
            Some((
                hits,
                idx,
                TopicSnippet {
                    triggers: raw.triggers.clone(),
                    content,
                },
            ))
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored
        .into_iter()
        .take(MAX_TOPIC_SNIPPETS)
        .map(|(_, _, snippet)| snippet)
        .collect()
}

fn trigger_matches(trig: &str, kind_lc: &str, text_lc: &str, words: &HashSet<String>) -> bool {
    if !kind_lc.is_empty() && trig == kind_lc {
        return true;
    }
    if trig.chars().any(char::is_whitespace) {
        return text_lc.contains(trig);
    }
    if trig.chars().count() <= 3 {
        let is_cyrillic = trig.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c));
        return words
            .iter()
            .any(|w| w == trig || (is_cyrillic && w.starts_with(trig)));
    }
    text_lc.contains(trig)
}

#[derive(Debug, Clone)]
struct DigestSection {
    heading: Option<String>,
    is_graveyard: bool,
    items: Vec<String>,
}

/// Zero-LLM compression of `BACKLOG.md` (and any "Кладбище"/graveyard section)
/// into at most `MAX_BACKLOG_DIGEST_CHARS`, giving priority to rejected/anti-goal sections.
pub fn build_backlog_digest(backlog_raw: &str) -> String {
    let stripped = strip_html_comments(backlog_raw);
    let sections = parse_backlog_sections(&stripped);

    let mut graveyard_parts: Vec<String> = Vec::new();
    let mut normal_parts: Vec<String> = Vec::new();

    for sec in sections {
        if sec.items.is_empty() {
            continue;
        }
        let mut block = Vec::new();
        if let Some(h) = sec.heading {
            block.push(h);
        }
        block.extend(sec.items);
        let rendered = scrub_sensitive(&block.join("\n"));
        if rendered.trim().is_empty() {
            continue;
        }
        if sec.is_graveyard {
            graveyard_parts.push(rendered);
        } else {
            normal_parts.push(rendered);
        }
    }

    let graveyard_text = graveyard_parts.join("\n\n");
    let normal_text = normal_parts.join("\n\n");
    merge_digest_parts(&graveyard_text, &normal_text)
}

fn strip_html_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 4..];
        if let Some(end) = after.find("-->") {
            rest = &after[end + 3..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn parse_backlog_sections(raw: &str) -> Vec<DigestSection> {
    let mut sections: Vec<DigestSection> = Vec::new();
    let mut current = DigestSection {
        heading: None,
        is_graveyard: false,
        items: Vec::new(),
    };
    let mut in_code_fence = false;

    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            in_code_fence = !in_code_fence;
            continue;
        }
        if in_code_fence {
            continue;
        }

        if let Some((level, title)) = parse_markdown_heading(trimmed) {
            if (1..=3).contains(&level) {
                if !current.items.is_empty() || current.heading.is_some() {
                    sections.push(current);
                }
                current = DigestSection {
                    heading: Some(trimmed.to_string()),
                    is_graveyard: is_graveyard_heading(title),
                    items: Vec::new(),
                };
                continue;
            }
        }

        if trimmed.is_empty() || is_horizontal_rule(trimmed) || is_table_separator(trimmed) {
            continue;
        }

        if current.is_graveyard || is_list_item(trimmed) {
            current
                .items
                .push(truncate_chars(trimmed, MAX_DIGEST_BULLET_CHARS));
        }
    }

    if !current.items.is_empty() || current.heading.is_some() {
        sections.push(current);
    }
    sections
}

fn is_graveyard_heading(title: &str) -> bool {
    let lc = title.to_lowercase();
    [
        "кладбищ",
        "graveyard",
        "отклон",
        "rejected",
        "не делаем",
        "anti-goals",
    ]
    .iter()
    .any(|kw| lc.contains(kw))
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    trimmed.len() >= 3
        && (trimmed.chars().all(|c| c == '-')
            || trimmed.chars().all(|c| c == '*')
            || trimmed.chars().all(|c| c == '_'))
}

fn is_table_separator(trimmed: &str) -> bool {
    trimmed.contains('|')
        && trimmed.contains('-')
        && trimmed
            .chars()
            .all(|c| c == '|' || c == '-' || c == ':' || c.is_whitespace())
}

fn is_list_item(trimmed: &str) -> bool {
    if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
        return true;
    }
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    digits > 0 && trimmed[digits..].starts_with(". ")
}

fn merge_digest_parts(graveyard_text: &str, normal_text: &str) -> String {
    let g_trim = graveyard_text.trim();
    let n_trim = normal_text.trim();
    if g_trim.is_empty() && n_trim.is_empty() {
        return String::new();
    }
    if g_trim.is_empty() {
        return truncate_chars(n_trim, MAX_BACKLOG_DIGEST_CHARS);
    }
    if n_trim.is_empty() {
        return truncate_chars(g_trim, MAX_BACKLOG_DIGEST_CHARS);
    }

    let avail = MAX_BACKLOG_DIGEST_CHARS.saturating_sub(2);
    let g_len = g_trim.chars().count();
    let n_len = n_trim.chars().count();

    if g_len + n_len <= avail {
        return format!("{g_trim}\n\n{n_trim}");
    }

    let (g_budget, n_budget) = if n_len <= avail.saturating_sub(MAX_GRAVEYARD_DIGEST_CHARS) {
        (avail - n_len, n_len)
    } else if g_len <= MAX_GRAVEYARD_DIGEST_CHARS {
        (g_len, avail - g_len)
    } else {
        (
            MAX_GRAVEYARD_DIGEST_CHARS,
            avail - MAX_GRAVEYARD_DIGEST_CHARS,
        )
    };

    let g_part = truncate_chars(g_trim, g_budget);
    let n_part = truncate_chars(n_trim, n_budget);
    truncate_chars(&format!("{g_part}\n\n{n_part}"), MAX_BACKLOG_DIGEST_CHARS)
}

fn collapse_blank_lines(text: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut prev_blank = true;
    for line in text.lines() {
        let blank = line.trim().is_empty();
        if blank && prev_blank {
            continue;
        }
        out.push(line.trim_end());
        prev_blank = blank;
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    out.join("\n")
}

/// Build the tiered zero-bloat context bundle for a single ticket triage packet.
pub fn build_project_context_bundle(
    proj: &ProjectConfig,
    ticket_kind: &str,
    ticket_text: &str,
) -> ProjectContextBundle {
    let (project_context, topic_snippets) = proj
        .resolve_context_path()
        .and_then(|path| fs::read_to_string(path).ok())
        .map(|raw| parse_project_context(&raw, ticket_kind, ticket_text))
        .unwrap_or_default();

    let backlog_path = proj.backlog_path();
    let backlog_digest = if backlog_path.is_file() {
        fs::read_to_string(&backlog_path)
            .map(|raw| build_backlog_digest(&raw))
            .unwrap_or_default()
    } else {
        String::new()
    };

    ProjectContextBundle {
        project_context,
        topic_snippets,
        backlog_digest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_base_context_selects_top2_snippets_and_scrubs_secrets() {
        let raw = "\
## Продукт
Аудиоплеер и караоке для личной коллекции (C:\\Users\\alice\\music).

## Стек
Rust + React + token 123456789:ABCDEFGHIJKLMNOPQRSTUVWXYZ12345

## [плеер, audio, звук]
Плеер играет через WebAudio и MSE, часто жалуются на перемотку.

## [караоке, lyrics, текст]
Караоке-подсветка зависит от LRC-таймкодов и синхронизации.

## [ux, дизайн, интерфейс]
Тёмная тема и мобильная сетка плеера.
";
        let (base, snippets) = parse_project_context(
            raw,
            "ux",
            "В караоке при переключении трека текст не совпадает со звуком",
        );
        assert!(base.contains("Аудиоплеер и караоке"));
        assert!(base.contains("[LOCAL_PATH]"));
        assert!(base.contains("[REDACTED_TOKEN]"));
        assert!(!base.contains("alice"));
        assert!(!base.contains("ABCDEFGHIJKLMNOPQRSTUVWXYZ12345"));
        assert!(!base.contains("LRC-таймкодов"));

        assert_eq!(snippets.len(), MAX_TOPIC_SNIPPETS);
        assert_eq!(snippets[0].triggers, vec!["караоке", "lyrics", "текст"]);
        assert!(snippets[0].content.contains("LRC-таймкодов"));
        assert_eq!(snippets[1].triggers, vec!["плеер", "audio", "звук"]);
    }

    #[test]
    fn builds_backlog_digest_prioritizing_graveyard_and_respecting_cap() {
        let mut raw = String::from(
            "# Backlog\n\n<!-- hidden comment -->\n## Основные задачи\n---\n| Col | Val |\n| --- | --- |\n",
        );
        for i in 0..45 {
            raw.push_str(&format!(
                "- Задача #{i}: очень длинное описание фичи и деталей реализации которое должно усекаться до ста сорока символов чтобы не раздувать контекст зря\n"
            ));
        }
        raw.push_str("\n## Кладбище (отклонённые идеи)\n");
        raw.push_str(
            "- Социальная лента друзей — отклонено: перегружает экран C:\\Users\\bob\\proj\n",
        );
        raw.push_str("- Встроенный крипто-кошелёк — не делаем никогда\n");

        let digest = build_backlog_digest(&raw);
        assert!(digest.chars().count() <= MAX_BACKLOG_DIGEST_CHARS);
        assert!(digest.contains("Кладбище"));
        assert!(digest.contains("Социальная лента друзей"));
        assert!(digest.contains("[LOCAL_PATH]"));
        assert!(!digest.contains("bob"));
        assert!(!digest.contains("hidden comment"));
        assert!(!digest.contains("| --- |"));
    }

    #[test]
    fn bundle_falls_back_gracefully_when_files_are_missing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let proj = ProjectConfig {
            name: "EmptyProj".into(),
            prefix: "EP".into(),
            root_path: dir.path().to_string_lossy().to_string(),
            backlog_rel_path: "docs/BACKLOG.md".into(),
            context_rel_path: None,
            chat_id: None,
            areas: vec!["other".into()],
        };
        let bundle = build_project_context_bundle(&proj, "bug", "что-то упало");
        assert!(bundle.project_context.is_empty());
        assert!(bundle.topic_snippets.is_empty());
        assert!(bundle.backlog_digest.is_empty());
    }
}
