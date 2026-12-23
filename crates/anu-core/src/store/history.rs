//! Multi-turn conversation history budgeting.
//!
//! Keeps the system prompt (if any) and the newest whole messages that fit
//! within a configurable character limit. Oldest messages are dropped first,
//! no message is ever split, empty assistant messages are skipped, and the
//! newest user message is never dropped even if it alone exceeds the limit.

use crate::providers::{ChatMessage, Role};

pub const DEFAULT_HISTORY_CHAR_BUDGET: usize = 24_000;

/// Applies a character budget to conversation history.
///
/// - `system_prompt` (if present) is always counted first and preserved intact.
/// - Empty or whitespace-only assistant messages (e.g. stopped/errored before
///   the first token) and embedded `Role::System` entries are never sent.
/// - Messages are scanned newest-to-oldest; whole messages are kept while they fit
///   under `max_chars`.
/// - Oldest messages are dropped first and no message is ever split.
/// - The newest user message is never dropped: if it alone (or with the system
///   prompt) exceeds `max_chars`, it is returned whole with the system prompt
///   and no older history.
pub fn apply_history_budget(
    system_prompt: Option<&str>,
    messages: &[ChatMessage],
    max_chars: usize,
) -> (Option<String>, Vec<ChatMessage>) {
    let kept_system = system_prompt
        .map(str::to_owned)
        .filter(|s| !s.trim().is_empty());

    let filtered: Vec<&ChatMessage> = messages
        .iter()
        .filter(|msg| match msg.role {
            Role::System => false,
            Role::Assistant => !msg.content.trim().is_empty(),
            Role::User => true,
        })
        .collect();

    let mut used = kept_system
        .as_deref()
        .map(|s| s.chars().count())
        .unwrap_or(0);

    let mut kept_rev: Vec<ChatMessage> = Vec::new();
    for msg in filtered.iter().rev() {
        let len = msg.content.chars().count();
        if used.saturating_add(len) <= max_chars {
            used = used.saturating_add(len);
            kept_rev.push((*msg).clone());
        } else {
            break;
        }
    }

    if kept_rev.is_empty() {
        if let Some(newest_user) = filtered
            .last()
            .filter(|msg| matches!(msg.role, Role::User))
        {
            return (kept_system, vec![(*newest_user).clone()]);
        }
    }

    kept_rev.reverse();
    (kept_system, kept_rev)
}

#[cfg(test)]
mod tests {
    use super::apply_history_budget;
    use crate::providers::{ChatMessage, Role};

    fn msg(role: Role, content: &str) -> ChatMessage {
        ChatMessage {
            role,
            content: content.to_owned(),
        }
    }

    #[test]
    fn keeps_system_prompt_and_newest_whole_messages() {
        let system = "You are Anu."; // 12 chars
        let history = vec![
            msg(Role::User, "first-1111"),     // 10
            msg(Role::Assistant, "second-22"), // 9
            msg(Role::User, "third-3333"),     // 10
            msg(Role::Assistant, "fourth-44"), // 9
            msg(Role::User, "fifth-5555"),     // 10
        ];

        // Budget: 12 (system) + 10 (fifth) + 9 (fourth) = 31 chars.
        let (kept_sys, kept) = apply_history_budget(Some(system), &history, 35);
        assert_eq!(kept_sys.as_deref(), Some(system));
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].content, "fourth-44");
        assert_eq!(kept[1].content, "fifth-5555");
    }

    #[test]
    fn never_drops_or_splits_oversized_newest_user_message() {
        let system = "Sys"; // 3 chars
        let huge = "this-single-message-is-longer-than-budget";
        let history = vec![
            msg(Role::User, "old"),
            msg(Role::Assistant, "old reply"),
            msg(Role::User, huge),
        ];

        let (kept_sys, kept) = apply_history_budget(Some(system), &history, 15);
        assert_eq!(kept_sys.as_deref(), Some(system));
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].role, Role::User);
        assert_eq!(kept[0].content, huge);
    }

    #[test]
    fn skips_empty_and_whitespace_assistant_messages() {
        let history = vec![
            msg(Role::User, "first"),
            msg(Role::Assistant, ""),
            msg(Role::User, "second"),
            msg(Role::Assistant, "   \n\t  "),
            msg(Role::User, "third"),
        ];

        let (kept_sys, kept) = apply_history_budget(Some("Sys"), &history, 24_000);
        assert_eq!(kept_sys.as_deref(), Some("Sys"));
        assert_eq!(kept.len(), 3);
        assert!(kept.iter().all(|m| m.role == Role::User));
        assert_eq!(kept[0].content, "first");
        assert_eq!(kept[1].content, "second");
        assert_eq!(kept[2].content, "third");
    }

    #[test]
    fn drops_oldest_first_when_no_system_prompt() {
        let history = vec![
            msg(Role::User, "12345"),
            msg(Role::Assistant, "67890"),
            msg(Role::User, "abcde"),
        ];

        let (kept_sys, kept) = apply_history_budget(None, &history, 10);
        assert_eq!(kept_sys, None);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].content, "67890");
        assert_eq!(kept[1].content, "abcde");
    }
}
