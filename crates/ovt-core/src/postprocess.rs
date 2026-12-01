//! Deterministic text post-processing applied after ASR/LLM and before
//! insertion: voice snippets (spoken cue → saved text), spacing between CJK
//! and Latin text, and an optional trailing full stop removal for chat-style
//! messages. Nothing here calls a provider, so it is cheap and testable.

use crate::config::{DictationSettings, Snippet};

/// Whole-utterance snippet lookup. Returns the saved text when the transcript
/// is nothing but a snippet cue (ignoring case, surrounding whitespace and
/// punctuation that ASR or cleanup may have added, e.g. "My email.").
pub fn whole_snippet<'a>(snippets: &'a [Snippet], text: &str) -> Option<&'a str> {
    let spoken = normalize_cue(text);
    if spoken.is_empty() {
        return None;
    }
    snippets
        .iter()
        .find(|snippet| {
            let cue = normalize_cue(&snippet.trigger);
            !cue.is_empty() && cue == spoken && !snippet.text.trim().is_empty()
        })
        .map(|snippet| snippet.text.as_str())
}

/// Replace snippet cues that appear inside a longer text. Latin cues only
/// match on word boundaries ("my email" does not match inside "dummy emails");
/// cues containing CJK characters match anywhere. Longer cues win over
/// shorter ones that overlap them.
pub fn expand_inline_snippets(snippets: &[Snippet], text: &str) -> String {
    let mut rules: Vec<(&str, &str)> = snippets
        .iter()
        .map(|snippet| (snippet.trigger.trim(), snippet.text.as_str()))
        .filter(|(cue, expansion)| !cue.is_empty() && !expansion.trim().is_empty())
        .collect();
    if rules.is_empty() {
        return text.to_string();
    }
    rules.sort_by_key(|(cue, _)| std::cmp::Reverse(cue.chars().count()));

    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = chars.iter().map(|c| lower_char(*c)).collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    'outer: while i < chars.len() {
        for (cue, expansion) in &rules {
            let cue_lower: Vec<char> = cue.chars().map(lower_char).collect();
            let end = i + cue_lower.len();
            if end > chars.len() || lower[i..end] != cue_lower[..] {
                continue;
            }
            let needs_boundary = !cue_lower.iter().any(|c| is_cjk(*c));
            if needs_boundary {
                let before_ok = i == 0 || !is_word_char(chars[i - 1]);
                let after_ok = end == chars.len() || !is_word_char(chars[end]);
                if !before_ok || !after_ok {
                    continue;
                }
            }
            out.push_str(expansion);
            i = end;
            continue 'outer;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Insert a space between CJK characters and adjacent ASCII letters or digits
/// ("用Rust写的3个工具" → "用 Rust 写的 3 个工具"). Existing spacing and
/// punctuation are left alone.
pub fn space_cjk_latin(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut prev: Option<char> = None;
    for c in text.chars() {
        if let Some(p) = prev {
            if (is_cjk(p) && is_latin_alnum(c)) || (is_latin_alnum(p) && is_cjk(c)) {
                out.push(' ');
            }
        }
        out.push(c);
        prev = Some(c);
    }
    out
}

/// Drop one sentence-final full stop ("." or "。"), the way people type chat
/// messages. Only the very last stop is removed; earlier sentences keep theirs,
/// and ellipses ("...", "。。") are left alone.
pub fn drop_trailing_period(text: &str) -> String {
    let trimmed = text.trim_end();
    let mut chars = trimmed.chars().rev();
    let last = chars.next();
    let before = chars.next();
    match (last, before) {
        (Some('.'), Some('.')) | (Some('。'), Some('。')) => trimmed.to_string(),
        (Some('.') | Some('。'), _) => {
            let cut = trimmed.char_indices().last().map_or(0, |(index, _)| index);
            trimmed[..cut].trim_end().to_string()
        }
        _ => trimmed.to_string(),
    }
}

/// Formatting applied to every dictated or translated result.
pub fn format_output(settings: &DictationSettings, text: &str) -> String {
    let mut out = text.to_string();
    if settings.cjk_spacing {
        out = space_cjk_latin(&out);
    }
    if settings.drop_trailing_period {
        out = drop_trailing_period(&out);
    }
    out
}

fn normalize_cue(text: &str) -> String {
    text.trim()
        .trim_matches(|c: char| c.is_whitespace() || is_cue_punctuation(c))
        .chars()
        .map(lower_char)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_cue_punctuation(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(
            c,
            '。' | '，'
                | '！'
                | '？'
                | '、'
                | '；'
                | '：'
                | '“'
                | '”'
                | '‘'
                | '’'
                | '…'
                | '「'
                | '」'
        )
}

fn lower_char(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() && !is_cjk(c)
}

fn is_latin_alnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

/// Han ideographs plus Japanese kana. Hangul is excluded on purpose: Korean
/// already separates words with spaces.
pub fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF   // Hiragana, Katakana
        | 0x3400..=0x4DBF // CJK Extension A
        | 0x4E00..=0x9FFF // CJK Unified Ideographs
        | 0xF900..=0xFAFF // CJK Compatibility Ideographs
        | 0x20000..=0x2FA1F)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snip(trigger: &str, text: &str) -> Snippet {
        Snippet {
            trigger: trigger.into(),
            text: text.into(),
        }
    }

    #[test]
    fn whole_snippet_ignores_case_and_punctuation() {
        let snippets = vec![
            snip("my email", "me@example.com"),
            snip("签名", "此致\n敬礼"),
        ];
        assert_eq!(
            whole_snippet(&snippets, "My email."),
            Some("me@example.com")
        );
        assert_eq!(
            whole_snippet(&snippets, "  my   EMAIL!  "),
            Some("me@example.com")
        );
        assert_eq!(whole_snippet(&snippets, "签名。"), Some("此致\n敬礼"));
        assert_eq!(whole_snippet(&snippets, "my email is broken"), None);
        assert_eq!(whole_snippet(&snippets, "..."), None);
    }

    #[test]
    fn blank_snippets_never_match() {
        let snippets = vec![snip("", "x"), snip("cue", "  ")];
        assert_eq!(whole_snippet(&snippets, "cue"), None);
        assert_eq!(
            expand_inline_snippets(&snippets, "a cue here"),
            "a cue here"
        );
    }

    #[test]
    fn inline_snippets_respect_word_boundaries() {
        let snippets = vec![snip("my email", "me@example.com")];
        assert_eq!(
            expand_inline_snippets(&snippets, "Send it to My Email today."),
            "Send it to me@example.com today."
        );
        assert_eq!(
            expand_inline_snippets(&snippets, "dummy emails stay"),
            "dummy emails stay"
        );
    }

    #[test]
    fn inline_snippets_prefer_longer_cues_and_match_cjk_anywhere() {
        let snippets = vec![snip("地址", "A"), snip("公司地址", "北京市海淀区")];
        assert_eq!(
            expand_inline_snippets(&snippets, "请寄到公司地址谢谢"),
            "请寄到北京市海淀区谢谢"
        );
        assert_eq!(expand_inline_snippets(&snippets, "家庭地址"), "家庭A");
    }

    #[test]
    fn spaces_between_cjk_and_latin() {
        assert_eq!(
            space_cjk_latin("用Rust写的3个工具"),
            "用 Rust 写的 3 个工具"
        );
        assert_eq!(space_cjk_latin("用 Rust 写"), "用 Rust 写");
        assert_eq!(space_cjk_latin("版本v0.1.3发布"), "版本 v0.1.3 发布");
        assert_eq!(space_cjk_latin("中文，English。"), "中文，English。");
        assert_eq!(space_cjk_latin("plain English"), "plain English");
    }

    #[test]
    fn drops_only_a_single_final_period() {
        assert_eq!(drop_trailing_period("Sounds good."), "Sounds good");
        assert_eq!(drop_trailing_period("好的。"), "好的");
        assert_eq!(drop_trailing_period("One. Two.  "), "One. Two");
        assert_eq!(drop_trailing_period("Wait..."), "Wait...");
        assert_eq!(drop_trailing_period("嗯。。"), "嗯。。");
        assert_eq!(drop_trailing_period("Really?"), "Really?");
        assert_eq!(drop_trailing_period("We need 3."), "We need 3");
        assert_eq!(drop_trailing_period(""), "");
    }

    #[test]
    fn format_output_honours_settings() {
        let mut settings = DictationSettings::default();
        assert_eq!(format_output(&settings, "用Rust。"), "用Rust。");
        settings.cjk_spacing = true;
        settings.drop_trailing_period = true;
        assert_eq!(format_output(&settings, "用Rust。"), "用 Rust");
    }
}
