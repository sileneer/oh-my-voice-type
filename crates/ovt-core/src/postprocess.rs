//! Deterministic text post-processing applied after ASR/LLM and before
//! insertion: voice snippets (spoken cue → saved text), spacing between CJK
//! and Latin text, and an optional trailing full stop removal for chat-style
//! messages. Nothing here calls a provider, so it is cheap and testable.

use crate::config::{DictationSettings, PunctuationStyle, Replacement, Snippet};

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
    let rules: Vec<(&str, &str)> = snippets
        .iter()
        .map(|snippet| (snippet.trigger.trim(), snippet.text.as_str()))
        .filter(|(cue, expansion)| !cue.is_empty() && !expansion.trim().is_empty())
        .collect();
    replace_inline_rules(&rules, text)
}

/// Apply the user's deterministic find-and-replace rules to the final text.
/// Matching is the same as inline snippets (whole words for Latin text,
/// anywhere for CJK, longer sources first); an empty result deletes the match,
/// which is how filler phrases are removed.
pub fn apply_replacements(replacements: &[Replacement], text: &str) -> String {
    let rules: Vec<(&str, &str)> = replacements
        .iter()
        .map(|replacement| (replacement.from.trim(), replacement.to.as_str()))
        .filter(|(from, _)| !from.is_empty())
        .collect();
    replace_inline_rules(&rules, text)
}

/// Replace rules in one left-to-right pass. Latin-only cues must stand on word
/// boundaries ("my email" does not match inside "dummy emails"); cues with CJK
/// characters match anywhere. Longer cues win over shorter overlapping ones.
fn replace_inline_rules(rules: &[(&str, &str)], text: &str) -> String {
    if rules.is_empty() {
        return text.to_string();
    }
    let mut prepared: Vec<(Vec<char>, bool, &str)> = rules
        .iter()
        .map(|(cue, expansion)| {
            let cue_lower: Vec<char> = cue.chars().map(lower_char).collect();
            let needs_boundary = !cue_lower.iter().any(|c| is_cjk(*c));
            (cue_lower, needs_boundary, *expansion)
        })
        .collect();
    prepared.sort_by_key(|(cue_lower, _, _)| std::cmp::Reverse(cue_lower.len()));

    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = chars.iter().map(|c| lower_char(*c)).collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    'outer: while i < chars.len() {
        for (cue_lower, needs_boundary, expansion) in &prepared {
            let end = i + cue_lower.len();
            if end > chars.len() || lower[i..end] != cue_lower[..] {
                continue;
            }
            if *needs_boundary {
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

/// Local date and time values filled into snippet placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceholderValues {
    /// Local calendar date, e.g. "2026-12-01".
    pub date: String,
    /// Local 24-hour time, e.g. "14:03".
    pub time: String,
}

impl PlaceholderValues {
    /// The current local date and time.
    pub fn now() -> Self {
        let now = chrono::Local::now();
        Self {
            date: now.format("%Y-%m-%d").to_string(),
            time: now.format("%H:%M").to_string(),
        }
    }
}

/// Expand `{date}`, `{time}` and `{datetime}` in snippet or replacement text.
/// Keys are case-insensitive; anything else between braces is left alone.
pub fn expand_placeholders(text: &str, values: &PlaceholderValues) -> String {
    if !text.contains('{') {
        return text.to_string();
    }
    let datetime = format!("{} {}", values.date, values.time);
    let mut out = text.to_string();
    for (key, value) in [
        ("date", values.date.as_str()),
        ("time", values.time.as_str()),
        ("datetime", datetime.as_str()),
    ] {
        out = replace_ascii_case_insensitive(&out, &format!("{{{key}}}"), value);
    }
    out
}

/// Replace every occurrence of an ASCII-only needle regardless of case. The
/// ASCII lowercasing keeps byte offsets identical, so slicing stays valid.
fn replace_ascii_case_insensitive(text: &str, needle: &str, replacement: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let needle = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut start = 0;
    while let Some(index) = lower[start..].find(&needle) {
        let at = start + index;
        out.push_str(&text[start..at]);
        out.push_str(replacement);
        start = at + needle.len();
    }
    out.push_str(&text[start..]);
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

/// Spoken formatting commands and the break each one inserts. Longer phrases
/// come first so "另起一段" wins over a shorter overlapping phrase.
const VOICE_COMMANDS: &[(&str, &str)] = &[
    ("new paragraph", "\n\n"),
    ("next paragraph", "\n\n"),
    ("new line", "\n"),
    ("newline", "\n"),
    ("next line", "\n"),
    ("另起一段", "\n\n"),
    ("新的一段", "\n\n"),
    ("新段落", "\n\n"),
    ("另起一行", "\n"),
    ("换行", "\n"),
];

/// Whole-utterance commands that take back the previous insertion instead of
/// typing anything. Only the exact phrase counts ("scratch that sentence" is
/// dictated as usual), and trailing punctuation is ignored because speech
/// recognition usually adds it.
pub fn is_scratch_command(text: &str) -> bool {
    const COMMANDS: &[&str] = &[
        "scratch that",
        "undo that",
        "delete that",
        "撤销",
        "撤回",
        "撤销刚才的",
        "撤回刚才的",
        "删除刚才的",
        "删掉刚才的",
    ];
    let trimmed = text
        .trim()
        .trim_end_matches(|c: char| {
            c.is_whitespace() || matches!(c, '.' | ',' | '!' | '?' | '。' | '，' | '！' | '？')
        })
        .to_lowercase();
    let collapsed = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    COMMANDS.contains(&collapsed.as_str())
}

/// Replace spoken "new line" / "new paragraph" / "换行" / "另起一段" with line
/// breaks. A phrase only counts as a command when it stands on its own:
/// at the start or end of the text, or set off by whitespace or punctuation
/// on both sides. "自动换行功能" and "a new line of products" are left alone
/// unless ASR punctuated them as separate clauses. Commas and spaces before
/// the command and punctuation right after it are dropped, so
/// "第一行。换行。第二行" becomes "第一行。\n第二行".
pub fn apply_voice_commands(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = chars.iter().map(|c| lower_char(*c)).collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    'outer: while i < chars.len() {
        for (phrase, replacement) in VOICE_COMMANDS {
            let phrase: Vec<char> = phrase.chars().collect();
            let end = i + phrase.len();
            if end > chars.len() || lower[i..end] != phrase[..] {
                continue;
            }
            let before_ok = i == 0 || is_command_separator(chars[i - 1]);
            let after_ok = end == chars.len() || is_command_separator(chars[end]);
            if !before_ok || !after_ok {
                continue;
            }
            // Spaces alone do not make a clause ("a new line of products"):
            // require punctuation or a text edge on at least one side.
            let punct_before = chars[..i]
                .iter()
                .rev()
                .find(|c| !c.is_whitespace())
                .is_none_or(|c| is_cue_punctuation(*c));
            let punct_after = chars[end..]
                .iter()
                .find(|c| !c.is_whitespace())
                .is_none_or(|c| is_cue_punctuation(*c));
            if !punct_before && !punct_after {
                continue;
            }
            // Drop the separator run (spaces, commas) that led into the command.
            while out
                .chars()
                .last()
                .is_some_and(|c| c == ' ' || c == '\t' || is_soft_separator(c))
            {
                out.pop();
            }
            out.push_str(replacement);
            // Skip punctuation and spaces that ASR put after the command.
            let mut j = end;
            while j < chars.len()
                && (chars[j] == ' ' || chars[j] == '\t' || is_cue_punctuation(chars[j]))
            {
                j += 1;
            }
            // Lines never start with spaces; a following line break stays.
            i = j;
            continue 'outer;
        }
        out.push(chars[i]);
        i += 1;
    }
    // A command at the very start or end leaves stray breaks; trim spaces
    // only, so a deliberate trailing break survives.
    out.trim_matches(|c| c == ' ' || c == '\t').to_string()
}

fn is_command_separator(c: char) -> bool {
    c.is_whitespace() || is_cue_punctuation(c)
}

fn is_soft_separator(c: char) -> bool {
    matches!(c, ',' | '，' | '、' | ';' | '；' | ':' | '：')
}

/// Spoken Chinese punctuation names and the mark each one inserts. English
/// names are deliberately absent: "period" and "comma" are ordinary words, and
/// English speech recognition already punctuates on its own.
const SPOKEN_PUNCTUATION: &[(&str, &str)] = &[
    ("感叹号", "！"),
    ("省略号", "……"),
    ("破折号", "——"),
    ("问号", "？"),
    ("逗号", "，"),
    ("句号", "。"),
    ("分号", "；"),
    ("冒号", "："),
    ("顿号", "、"),
    ("叹号", "！"),
];

/// Replace spoken Chinese punctuation names ("逗号", "句号", …) with the mark
/// itself, so "你好，逗号，世界" becomes "你好，世界". A name only counts when
/// it stands on its own — set off by a pause, punctuation or a text edge on
/// both sides — so ordinary speech about punctuation ("这句话的逗号用得不对")
/// keeps its words. Runs before the LLM, which then sees normal punctuation.
pub fn apply_spoken_punctuation(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    'outer: while i < chars.len() {
        for (phrase, mark) in SPOKEN_PUNCTUATION {
            let phrase: Vec<char> = phrase.chars().collect();
            let end = i + phrase.len();
            if end > chars.len() || chars[i..end] != phrase[..] {
                continue;
            }
            if !(i == 0 || is_command_separator(chars[i - 1]))
                || !(end == chars.len() || is_command_separator(chars[end]))
            {
                continue;
            }
            // A clause edge or punctuation makes the word a command; spaces
            // alone do not ("用一个 逗号 分隔").
            let punct_before = chars[..i]
                .iter()
                .rev()
                .find(|c| !c.is_whitespace())
                .is_none_or(|c| is_cue_punctuation(*c));
            let punct_after = chars[end..]
                .iter()
                .find(|c| !c.is_whitespace())
                .is_none_or(|c| is_cue_punctuation(*c));
            if !punct_before && !punct_after {
                continue;
            }
            // The mark takes the place of the pause that led into the word.
            while out
                .chars()
                .last()
                .is_some_and(|c| c.is_whitespace() || is_sentence_punctuation(c))
            {
                out.pop();
            }
            if !out.ends_with(mark) {
                out.push_str(mark);
            }
            // Punctuation ASR put after the spoken name belongs to the mark.
            let mut j = end;
            while j < chars.len() && (chars[j].is_whitespace() || is_sentence_punctuation(chars[j]))
            {
                j += 1;
            }
            i = j;
            continue 'outer;
        }
        out.push(chars[i]);
        i += 1;
    }
    out.trim_end_matches([' ', '\t']).to_string()
}

fn is_sentence_punctuation(c: char) -> bool {
    matches!(
        c,
        ',' | '，'
            | '、'
            | '.'
            | '。'
            | '!'
            | '！'
            | '?'
            | '？'
            | ';'
            | '；'
            | ':'
            | '：'
            | '…'
            | '—'
    )
}

const FULL_HALF: &[(char, char)] = &[
    ('，', ','),
    ('。', '.'),
    ('！', '!'),
    ('？', '?'),
    ('：', ':'),
    ('；', ';'),
];

/// Convert half-width sentence punctuation that follows a Chinese or Japanese
/// character to its full-width form ("好的,谢谢." → "好的，谢谢。") and drop
/// the space ASR often leaves after it. Decimal points and marks after Latin
/// text are untouched.
pub fn cjk_full_width_punctuation(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let prev_cjk = i > 0 && is_cjk(chars[i - 1]);
        let full = FULL_HALF
            .iter()
            .find(|(_, half)| *half == c)
            .map(|(full, _)| *full);
        match full {
            // "..." after Chinese is an ellipsis, not three full stops.
            Some(full) if prev_cjk && !(c == '.' && chars.get(i + 1) == Some(&'.')) => {
                out.push(full);
                i += 1;
                while i < chars.len() && chars[i] == ' ' {
                    i += 1;
                }
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// Convert full-width sentence punctuation to half-width, adding a space
/// after it when more text follows ("你好，世界。" → "你好, 世界.").
pub fn half_width_punctuation(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (i, c) in chars.iter().enumerate() {
        match FULL_HALF.iter().find(|(full, _)| full == c) {
            Some((_, half)) => {
                out.push(*half);
                if let Some(next) = chars.get(i + 1) {
                    let next_is_mark = FULL_HALF.iter().any(|(f, h)| f == next || h == next);
                    if !next.is_whitespace() && !next_is_mark {
                        out.push(' ');
                    }
                }
            }
            None => out.push(*c),
        }
    }
    out
}

/// Formatting applied to every dictated or translated result.
pub fn format_output(settings: &DictationSettings, text: &str) -> String {
    let mut out = text.to_string();
    if settings.voice_commands {
        out = apply_voice_commands(&out);
    }
    match settings.punctuation_style {
        PunctuationStyle::Keep => {}
        PunctuationStyle::CjkFullWidth => out = cjk_full_width_punctuation(&out),
        PunctuationStyle::HalfWidth => out = half_width_punctuation(&out),
    }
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

/// CJK text, plus its punctuation and full-width forms: both sides of a part
/// boundary already carry their own spacing rules.
fn is_cjk_like(c: char) -> bool {
    is_cjk(c) || matches!(c as u32, 0x3000..=0x303F | 0xFF00..=0xFFEF)
}

/// Join the transcripts of consecutive audio parts the way a person would
/// write them: a space between Latin words, nothing around CJK text.
pub fn join_transcript_parts(parts: &[String]) -> String {
    let mut out = String::new();
    for part in parts {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let space = match (out.chars().last(), part.chars().next()) {
            (Some(prev), Some(next)) if !is_cjk_like(prev) && !is_cjk_like(next) => {
                !matches!(prev, '(' | '[' | '{' | '“' | '‘')
                    && !matches!(
                        next,
                        ',' | '.' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '%' | '”' | '’'
                    )
            }
            _ => false,
        };
        if space && !out.is_empty() {
            out.push(' ');
        }
        out.push_str(part);
    }
    out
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

    fn rep(from: &str, to: &str) -> Replacement {
        Replacement {
            from: from.into(),
            to: to.into(),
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
    fn replacements_fix_names_and_drop_fillers() {
        let rules = vec![
            rep("cube cronets", "Kubernetes"),
            rep("嗯", ""),
            rep("you know", ""),
        ];
        assert_eq!(
            apply_replacements(&rules, "Deploy cube cronets today."),
            "Deploy Kubernetes today."
        );
        // Whole words only for Latin text, case-insensitively.
        assert_eq!(
            apply_replacements(&rules, "The Cube Cronets docs."),
            "The Kubernetes docs."
        );
        assert_eq!(
            apply_replacements(&rules, "a cubecronets build"),
            "a cubecronets build"
        );
        // CJK rules match inside a sentence and an empty result deletes.
        assert_eq!(apply_replacements(&rules, "嗯我觉得可以"), "我觉得可以");
        assert_eq!(
            apply_replacements(&rules, "It is, you know, fine."),
            "It is, , fine."
        );
    }

    #[test]
    fn replacements_prefer_longer_sources_and_ignore_blank_rules() {
        let rules = vec![rep("", "x"), rep("API", "接口"), rep("API key", "密钥")];
        assert_eq!(
            apply_replacements(&rules, "Put the API key in the API tab."),
            "Put the 密钥 in the 接口 tab."
        );
        assert_eq!(
            apply_replacements(&rules, "Nothing to change."),
            "Nothing to change."
        );
    }

    #[test]
    fn placeholders_fill_date_and_time() {
        let values = PlaceholderValues {
            date: "2026-12-01".into(),
            time: "14:03".into(),
        };
        assert_eq!(
            expand_placeholders("Today is {date}.", &values),
            "Today is 2026-12-01."
        );
        assert_eq!(
            expand_placeholders("{DATE} at {Time}", &values),
            "2026-12-01 at 14:03"
        );
        assert_eq!(
            expand_placeholders("{datetime}", &values),
            "2026-12-01 14:03"
        );
        assert_eq!(
            expand_placeholders("{unknown} {date}", &values),
            "{unknown} 2026-12-01"
        );
        assert_eq!(expand_placeholders("nothing", &values), "nothing");
        assert_eq!(
            expand_placeholders("{date}/{date}", &values),
            "2026-12-01/2026-12-01"
        );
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
    fn voice_commands_insert_breaks() {
        assert_eq!(
            apply_voice_commands("第一行。换行。第二行"),
            "第一行。\n第二行"
        );
        assert_eq!(
            apply_voice_commands("Dear team, new paragraph. Thanks for coming."),
            "Dear team\n\nThanks for coming."
        );
        assert_eq!(
            apply_voice_commands("First item. New line, second item"),
            "First item.\nsecond item"
        );
        assert_eq!(apply_voice_commands("标题，另起一段，正文"), "标题\n\n正文");
        // Not a standalone clause: left alone.
        assert_eq!(apply_voice_commands("自动换行功能"), "自动换行功能");
        assert_eq!(
            apply_voice_commands("a new line of products"),
            "a new line of products"
        );
        assert_eq!(apply_voice_commands("renewline"), "renewline");
    }

    #[test]
    fn spoken_punctuation_names_become_marks() {
        assert_eq!(apply_spoken_punctuation("你好，逗号，世界"), "你好，世界");
        assert_eq!(apply_spoken_punctuation("你好，句号"), "你好。");
        assert_eq!(apply_spoken_punctuation("真的吗，问号"), "真的吗？");
        assert_eq!(
            apply_spoken_punctuation("第一项，顿号，第二项"),
            "第一项、第二项"
        );
        assert_eq!(apply_spoken_punctuation("等等，省略号"), "等等……");
        assert_eq!(apply_spoken_punctuation("好，感叹号"), "好！");
        // Punctuation ASR put around the spoken name is absorbed, not doubled.
        assert_eq!(apply_spoken_punctuation("你好。句号。"), "你好。");
        // Ordinary speech about punctuation has no pause around the word.
        assert_eq!(
            apply_spoken_punctuation("这句话的逗号用得不对"),
            "这句话的逗号用得不对"
        );
        assert_eq!(apply_spoken_punctuation("自动句号处理"), "自动句号处理");
        // English names stay words; recognition already punctuates English.
        assert_eq!(apply_spoken_punctuation("a period, then"), "a period, then");
    }

    #[test]
    fn transcript_parts_join_like_written_text() {
        assert_eq!(
            join_transcript_parts(&["Hello.".into(), "Next part.".into()]),
            "Hello. Next part."
        );
        assert_eq!(
            join_transcript_parts(&["你好。".into(), "我们继续。".into()]),
            "你好。我们继续。"
        );
        assert_eq!(
            join_transcript_parts(&["Hello".into(), "，然后".into()]),
            "Hello，然后"
        );
        assert_eq!(
            join_transcript_parts(&["你好。".into(), "Next".into()]),
            "你好。Next"
        );
        assert_eq!(join_transcript_parts(&["  ".into(), "Only".into()]), "Only");
    }

    #[test]
    fn scratch_commands_are_whole_utterances_only() {
        assert!(is_scratch_command("scratch that"));
        assert!(is_scratch_command("Scratch that."));
        assert!(is_scratch_command(" undo   that! "));
        assert!(is_scratch_command("撤销。"));
        assert!(is_scratch_command("删除刚才的"));
        // Extra words mean the user is dictating, not undoing.
        assert!(!is_scratch_command("scratch that sentence"));
        assert!(!is_scratch_command("please undo that"));
        assert!(!is_scratch_command("撤销刚才的插入"));
        assert!(!is_scratch_command(""));
    }

    #[test]
    fn punctuation_width_conversion() {
        assert_eq!(
            cjk_full_width_punctuation("好的, 谢谢. 明天见?"),
            "好的，谢谢。明天见？"
        );
        assert_eq!(cjk_full_width_punctuation("版本 3.5 发布"), "版本 3.5 发布");
        assert_eq!(cjk_full_width_punctuation("OK, fine."), "OK, fine.");
        assert_eq!(cjk_full_width_punctuation("嗯..."), "嗯...");
        assert_eq!(half_width_punctuation("你好，世界。"), "你好, 世界.");
        assert_eq!(half_width_punctuation("真的？！"), "真的?!");
    }

    #[test]
    fn format_output_honours_settings() {
        let mut settings = DictationSettings {
            voice_commands: false,
            ..Default::default()
        };
        assert_eq!(format_output(&settings, "用Rust。"), "用Rust。");
        settings.cjk_spacing = true;
        settings.drop_trailing_period = true;
        assert_eq!(format_output(&settings, "用Rust。"), "用 Rust");
    }
}
