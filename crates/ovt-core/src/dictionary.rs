//! Personal dictionary: correct spellings of names/jargon. Terms feed ASR
//! hotword fields (through provider capability rules) and cleanup prompts.
//!
//! Ranking: higher hit count first; ties broken alphabetically so the budget
//! allocation is deterministic across runs and devices.

use crate::postprocess::is_cjk;
use serde::{Deserialize, Serialize};

/// Maximum characters of hotwords sent to prompt-style ASR fields (Whisper's
/// `prompt` caps around 224 tokens; 240 chars is conservative).
pub const HOTWORD_BUDGET_CHARS: usize = 240;

/// Maximum terms prefixed into the cleanup prompt (context is a token budget
/// too; the ranker keeps the most-used first).
pub const CLEANUP_TERM_LIMIT: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DictEntry {
    pub term: String,
    /// How many times the term was used/chose correct — higher ranks first.
    pub hits: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Dictionary {
    pub entries: Vec<DictEntry>,
}

impl Dictionary {
    pub fn add_term(&mut self, term: &str) {
        let term = term.trim();
        if term.is_empty() {
            return;
        }
        if let Some(e) = self
            .entries
            .iter_mut()
            .find(|e| e.term.eq_ignore_ascii_case(term))
        {
            e.hits += 1;
        } else {
            self.entries.push(DictEntry {
                term: term.to_string(),
                hits: 1,
            });
        }
        self.entries.sort_by_key(|e| std::cmp::Reverse(e.hits));
    }

    pub fn rename_term(&mut self, from: &str, to: &str) -> bool {
        let to = to.trim();
        if to.is_empty()
            || self
                .entries
                .iter()
                .any(|entry| entry.term.ne(from) && entry.term.eq_ignore_ascii_case(to))
        {
            return false;
        }
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.term.eq_ignore_ascii_case(from))
        else {
            return false;
        };
        entry.term = to.to_string();
        true
    }

    pub fn delete_term(&mut self, term: &str) -> bool {
        let before = self.entries.len();
        self.entries
            .retain(|entry| !entry.term.eq_ignore_ascii_case(term));
        before != self.entries.len()
    }

    pub fn rank(&self) -> Vec<&DictEntry> {
        let mut sorted: Vec<&DictEntry> = self.entries.iter().collect();
        sorted.sort_by(|a, b| b.hits.cmp(&a.hits).then(a.term.cmp(&b.term)));
        sorted
    }

    /// Ranked term strings (highest value first) for provider-side shaping.
    pub fn ranked_terms(&self) -> Vec<String> {
        self.rank().into_iter().map(|e| e.term.clone()).collect()
    }

    /// Terms prefixed into the cleanup prompt.
    pub fn prompt_terms(&self) -> Vec<String> {
        self.rank()
            .iter()
            .take(CLEANUP_TERM_LIMIT)
            .map(|e| e.term.clone())
            .collect()
    }

    /// Hotwords trimmed to a character budget, highest ranked first, without
    /// cutting words in half at the budget edge (clean words only).
    ///
    /// Kept for prompt-field providers (legacy call sites) and used by
    /// [`crate::providers::capabilities::HotwordRules::PromptField`] callers
    /// that only want the list itself.
    pub fn hotwords(&self, budget: usize) -> Vec<String> {
        let mut out = Vec::new();
        let mut used = 0usize;
        for term in self.ranked_terms() {
            let cost = term.chars().count() + 2; // ", "
            if used + cost > budget {
                continue;
            }
            used += cost;
            out.push(term);
        }
        out
    }
}

/// Ordinary words that are never worth learning as vocabulary. Kept small on
/// purpose: the suggestion is only offered, never added automatically.
const STOPWORDS: &[&str] = &[
    "a",
    "about",
    "after",
    "again",
    "against",
    "all",
    "also",
    "am",
    "an",
    "and",
    "any",
    "are",
    "as",
    "at",
    "back",
    "be",
    "because",
    "been",
    "before",
    "being",
    "best",
    "better",
    "between",
    "both",
    "but",
    "by",
    "can",
    "clear",
    "could",
    "did",
    "do",
    "does",
    "doing",
    "done",
    "down",
    "each",
    "easy",
    "even",
    "every",
    "few",
    "for",
    "from",
    "good",
    "great",
    "had",
    "has",
    "have",
    "he",
    "her",
    "here",
    "hers",
    "him",
    "his",
    "how",
    "i",
    "if",
    "in",
    "into",
    "is",
    "it",
    "its",
    "just",
    "know",
    "less",
    "like",
    "made",
    "make",
    "many",
    "may",
    "me",
    "might",
    "more",
    "most",
    "much",
    "must",
    "my",
    "need",
    "no",
    "not",
    "nothing",
    "now",
    "of",
    "off",
    "ok",
    "okay",
    "on",
    "once",
    "only",
    "or",
    "other",
    "our",
    "ours",
    "out",
    "over",
    "own",
    "really",
    "should",
    "simple",
    "so",
    "some",
    "something",
    "still",
    "such",
    "than",
    "that",
    "the",
    "their",
    "theirs",
    "them",
    "then",
    "there",
    "these",
    "they",
    "thing",
    "things",
    "think",
    "this",
    "those",
    "through",
    "to",
    "today",
    "tomorrow",
    "tonight",
    "too",
    "under",
    "up",
    "us",
    "very",
    "want",
    "was",
    "we",
    "well",
    "were",
    "what",
    "when",
    "where",
    "which",
    "while",
    "who",
    "why",
    "will",
    "with",
    "without",
    "would",
    "yes",
    "yesterday",
    "you",
    "your",
    "yours",
];

/// Common Chinese words and phrases a rewrite is likely to swap; none of them
/// is a name or term worth adding to the dictionary.
const STOPWORDS_CJK: &[&str] = &[
    "一个",
    "一些",
    "一定",
    "一起",
    "一样",
    "上午",
    "下午",
    "不是",
    "不能",
    "不要",
    "东西",
    "为了",
    "为什么",
    "了解",
    "事情",
    "什么",
    "今天",
    "他们",
    "但是",
    "你们",
    "使用",
    "例如",
    "信息",
    "觉得",
    "可以",
    "可能",
    "同时",
    "因为",
    "因此",
    "如果",
    "存在",
    "完成",
    "对于",
    "开始",
    "当然",
    "很多",
    "怎么",
    "总是",
    "我们",
    "或者",
    "所以",
    "所有",
    "接着",
    "提供",
    "支持",
    "方式",
    "明天",
    "昨天",
    "时候",
    "时间",
    "是否",
    "晚上",
    "最好",
    "有些",
    "然后",
    "现在",
    "由于",
    "而且",
    "看到",
    "知道",
    "确定",
    "第一",
    "第二",
    "第三",
    "简单",
    "管理",
    "结束",
    "继续",
    "自己",
    "虽然",
    "表示",
    "要求",
    "认为",
    "讨论",
    "通过",
    "非常",
    "首先",
    "进行",
    "那个",
    "那么",
    "这里",
    "这样",
    "这种",
    "问题",
    "附近",
    "除了",
    "随着",
];

/// Tokens are Latin words (letters/digits plus inner technical punctuation) and
/// single CJK characters, so a one-word correction is one changed span.
fn tokenize(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    // Punctuation glued to a word ("orchestration.") must not change the token.
    let flush = |tokens: &mut Vec<String>, current: &mut String| {
        let trimmed =
            current.trim_matches(|c: char| matches!(c, '.' | '-' | '_' | '\'' | '\u{2019}'));
        if !trimmed.is_empty() {
            tokens.push(trimmed.to_string());
        }
        current.clear();
    };
    for c in text.chars() {
        if is_cjk(c) {
            flush(&mut tokens, &mut current);
            tokens.push(c.to_string());
        } else if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '\'' | '\u{2019}') {
            current.push(c);
        } else {
            flush(&mut tokens, &mut current);
        }
    }
    flush(&mut tokens, &mut current);
    tokens
}

/// Join a changed span back into text: spaces only between Latin words.
fn join_tokens(tokens: &[String]) -> String {
    let mut out = String::new();
    for (index, token) in tokens.iter().enumerate() {
        let prev_latin = index > 0 && !tokens[index - 1].chars().all(is_cjk);
        let latin = !token.chars().all(is_cjk);
        if index > 0 && prev_latin && latin {
            out.push(' ');
        }
        out.push_str(token);
    }
    out.trim().to_string()
}

/// Candidate dictionary terms from a corrected transcript.
///
/// Compares the raw recognition with the inserted text and returns the single
/// local replacement when the two are otherwise nearly identical, e.g. "cube
/// cronets" → "Kubernetes". Suggestions are for the user to confirm; nothing is
/// added automatically, and ordinary words and existing terms are filtered out.
pub fn suggest_terms(raw: &str, final_text: &str, existing: &[String]) -> Vec<String> {
    let Some((_, candidate)) = correction(raw, final_text) else {
        return Vec::new();
    };
    if existing
        .iter()
        .any(|term| term.trim().eq_ignore_ascii_case(candidate.trim()))
    {
        return Vec::new();
    }
    vec![candidate]
}

/// A ready-to-use text replacement for the same correction, e.g. "cube
/// cronets" → "Kubernetes". Offering it is what makes a misheard name stay
/// fixed even when the dictionary hint alone does not win. `existing` holds the
/// `from` values of rules that are already configured.
pub fn suggest_replacement(
    raw: &str,
    final_text: &str,
    existing: &[String],
) -> Option<crate::config::Replacement> {
    let old = tokenize(raw);
    let (old_span, new_span) = corrected_span(raw, final_text)?;
    let to = join_tokens(&new_span);
    if !acceptable_candidate(&old, &to) {
        return None;
    }
    let from = join_tokens(&old_span);
    // A rule that matches a whole paragraph would fire everywhere; a rule that
    // repeats the result is a no-op.
    if from.is_empty()
        || from.eq_ignore_ascii_case(&to)
        || from.chars().count() > 80
        || old_span.len() > 12
        || existing
            .iter()
            .any(|rule| rule.trim().eq_ignore_ascii_case(&from))
    {
        return None;
    }
    Some(crate::config::Replacement { from, to })
}

/// The changed span plus the quality filters shared by both suggestions.
fn correction(raw: &str, final_text: &str) -> Option<(String, String)> {
    let old = tokenize(raw);
    let (old_span, new_span) = corrected_span(raw, final_text)?;
    let candidate = join_tokens(&new_span);
    if !acceptable_candidate(&old, &candidate) {
        return None;
    }
    Some((join_tokens(&old_span), candidate))
}

/// The single changed span when the raw and final texts are otherwise nearly
/// identical; `None` for insertions, deletions and rewrites.
fn corrected_span(raw: &str, final_text: &str) -> Option<(Vec<String>, Vec<String>)> {
    let old = tokenize(raw);
    let new = tokenize(final_text);
    if old.is_empty() || new.is_empty() || old == new {
        return None;
    }
    let old_lower: Vec<String> = old.iter().map(|token| token.to_lowercase()).collect();
    let new_lower: Vec<String> = new.iter().map(|token| token.to_lowercase()).collect();
    let mut prefix = 0;
    while prefix < old.len() && prefix < new.len() && old_lower[prefix] == new_lower[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < old.len() - prefix
        && suffix < new.len() - prefix
        && old_lower[old.len() - 1 - suffix] == new_lower[new.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let old_span = &old[prefix..old.len() - suffix];
    let new_span = &new[prefix..new.len() - suffix];
    // An insertion or a deletion is not a spelling correction.
    if old_span.is_empty() || new_span.is_empty() {
        return None;
    }
    let matched = prefix + suffix;
    // A rewrite, not a correction: too little of the sentence survived.
    if matched < 2 || matched * 2 < old.len().max(new.len()) {
        return None;
    }
    Some((old_span.to_vec(), new_span.to_vec()))
}

/// Whether a corrected span is worth offering at all: not an ordinary word, not
/// something the raw transcript already said elsewhere, not a stray character.
fn acceptable_candidate(old: &[String], candidate: &str) -> bool {
    let chars = candidate.chars().count();
    if !(2..=24).contains(&chars) || candidate.split_whitespace().count() > 8 {
        return false;
    }
    if !candidate.chars().any(|c| c.is_alphabetic()) {
        return false;
    }
    let normalized = candidate.to_lowercase();
    if STOPWORDS.contains(&normalized.as_str()) || STOPWORDS_CJK.contains(&candidate) {
        return false;
    }
    // A term that already occurs elsewhere in the raw transcript is not a new
    // spelling, and a lowercase Latin span shorter than five characters is
    // almost always an ordinary word the rewrite swapped.
    if old
        .iter()
        .any(|token| token.eq_ignore_ascii_case(candidate))
    {
        return false;
    }
    let latin = candidate.chars().all(|c| !is_cjk(c));
    !(latin && chars < 5 && candidate == candidate.to_lowercase())
}

/// Parse a term list for *Import*: one term per line, UTF-8 with or without a
/// BOM, blank lines and `#` comments ignored. A trailing `,<number>` is read as
/// the hit count ("Grafana, 4"); a comma that is part of the term itself
/// ("Beijing, China") is kept, because the suffix is not a number. Duplicates
/// are collapsed case-insensitively, keeping the first spelling and the larger
/// hit count.
pub fn parse_term_list(text: &str) -> Vec<DictEntry> {
    let mut entries: Vec<DictEntry> = Vec::new();
    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with('#') || line.eq_ignore_ascii_case("term") {
            continue;
        }
        if let Some((col1, col2)) = line.split_once(',') {
            if col1.trim().eq_ignore_ascii_case("term") && col2.trim().eq_ignore_ascii_case("hits")
            {
                continue;
            }
        }
        let (term, hits) = match line.rsplit_once(',') {
            Some((term, hits)) if hits.trim().parse::<u32>().is_ok() => {
                (term.trim(), hits.trim().parse::<u32>().unwrap_or(1).max(1))
            }
            _ => (line, 1),
        };
        let term = term.trim();
        if term.is_empty() {
            continue;
        }
        if let Some(existing) = entries
            .iter_mut()
            .find(|entry| entry.term.eq_ignore_ascii_case(term))
        {
            existing.hits = existing.hits.max(hits);
            continue;
        }
        entries.push(DictEntry {
            term: term.to_string(),
            hits,
        });
    }
    entries
}

/// Render the dictionary as the same term list that [`parse_term_list`] reads:
/// one term per line, with `, <hits>` only when the count is above one. The
/// output round-trips, including terms that contain a comma.
pub fn render_term_list(entries: &[DictEntry]) -> String {
    let mut out = String::new();
    for entry in entries {
        let term = entry.term.trim();
        if term.is_empty() {
            continue;
        }
        let looks_like_hits = term
            .rsplit_once(',')
            .is_some_and(|(_, suffix)| suffix.trim().parse::<u32>().is_ok());
        if entry.hits > 1 || looks_like_hits {
            out.push_str(&format!("{term}, {}\n", entry.hits.max(1)));
        } else {
            out.push_str(term);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_a_corrected_proper_noun() {
        assert_eq!(
            suggest_terms(
                "we use cube cronets for orchestration",
                "We use Kubernetes for orchestration.",
                &[]
            ),
            vec!["Kubernetes"]
        );
        assert_eq!(
            suggest_terms("send it to jon", "Send it to John.", &[]),
            vec!["John"]
        );
    }

    #[test]
    fn suggests_a_replacement_from_the_same_correction() {
        let rule = suggest_replacement(
            "we use cube cronets for orchestration",
            "We use Kubernetes for orchestration.",
            &[],
        )
        .expect("a correction should become a replacement");
        assert_eq!(rule.from, "cube cronets");
        assert_eq!(rule.to, "Kubernetes");
        // Rewrites, stopword swaps and already configured rules are not offered.
        assert!(suggest_replacement("make this shorter please", "Short.", &[]).is_none());
        assert!(suggest_replacement("it is good", "it is great", &[]).is_none());
        assert!(suggest_replacement(
            "we use cube cronets",
            "We use Kubernetes.",
            &["Cube Cronets".to_string()]
        )
        .is_none());
        assert!(suggest_replacement("hello world", "Hello, world.", &[]).is_none());
    }

    #[test]
    fn ignores_rewrites_stopwords_and_known_terms() {
        assert!(suggest_terms("make this shorter please", "Short.", &[]).is_empty());
        assert!(suggest_terms("it is good", "it is great", &[]).is_empty());
        assert!(suggest_terms(
            "we use cube cronets",
            "We use Kubernetes",
            &["kubernetes".to_string()]
        )
        .is_empty());
        assert!(suggest_terms("hello world", "Hello, world.", &[]).is_empty());
        assert!(suggest_terms("ship it today", "Ship it tomorrow", &[]).is_empty());
    }

    #[test]
    fn suggests_chinese_names_but_not_single_characters() {
        assert_eq!(
            suggest_terms("请发给张三", "请发给李四。", &[]),
            vec!["李四"]
        );
        // One-character differences are too ambiguous to suggest.
        assert!(suggest_terms("请转告王小明", "请转告王晓明", &[]).is_empty());
        assert!(suggest_terms("今天下午开会", "今天上午开会", &[]).is_empty());
    }

    #[test]
    fn parses_imported_term_lists() {
        let entries = parse_term_list(
            "\u{feff}Term\r\nKubernetes\r\n\r\n  Grafana , 4\r\n# comment\r\nkubernetes\r\nBeijing, China\r\n",
        );
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].term, "Kubernetes");
        assert_eq!(entries[0].hits, 1);
        assert_eq!(entries[1].term, "Grafana");
        assert_eq!(entries[1].hits, 4);
        // A comma inside the term survives when the suffix is not a number.
        assert_eq!(entries[2].term, "Beijing, China");
        assert_eq!(entries[2].hits, 1);
        // Empty input and header-only files import nothing.
        assert!(parse_term_list("").is_empty());
        assert!(parse_term_list("term\n\n").is_empty());
    }

    #[test]
    fn rendered_term_lists_round_trip() {
        let entries = vec![
            DictEntry {
                term: "Kubernetes".into(),
                hits: 1,
            },
            DictEntry {
                term: "Grafana".into(),
                hits: 4,
            },
            DictEntry {
                term: "Beijing, China".into(),
                hits: 2,
            },
        ];
        let rendered = render_term_list(&entries);
        assert!(rendered.contains("Kubernetes\n"));
        assert!(rendered.contains("Grafana, 4\n"));
        let parsed = parse_term_list(&rendered);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].term, "Kubernetes");
        assert_eq!(parsed[0].hits, 1);
        assert_eq!(parsed[1].term, "Grafana");
        assert_eq!(parsed[1].hits, 4);
        assert_eq!(parsed[2].term, "Beijing, China");
        assert_eq!(parsed[2].hits, 2);
    }

    #[test]
    fn ranks_by_hits_then_alphabetically() {
        let mut d = Dictionary::default();
        d.add_term("beta");
        d.add_term("alpha");
        d.add_term("beta");
        let ranked = d.ranked_terms();
        assert_eq!(ranked[0], "beta");
        assert_eq!(ranked[1], "alpha");

        let mut d = Dictionary::default();
        d.add_term("bravo");
        d.add_term("alpha");
        // equal hits -> alphabetical
        assert_eq!(d.ranked_terms(), vec!["alpha", "bravo"]);
    }

    #[test]
    fn respects_budget() {
        let mut d = Dictionary::default();
        for i in 0..100 {
            d.add_term(&format!("term{i:03}"));
        }
        let hot = d.hotwords(50);
        let joined_len: usize = hot.iter().map(|h| h.len() + 2).sum();
        assert!(joined_len <= 50);
        assert!(!hot.is_empty());
    }

    #[test]
    fn dedup_case_insensitive() {
        let mut d = Dictionary::default();
        d.add_term("Foo");
        d.add_term("foo");
        assert_eq!(d.entries.len(), 1);
        assert_eq!(d.entries[0].hits, 2);
    }

    #[test]
    fn prompt_terms_capped() {
        let mut d = Dictionary::default();
        for i in 0..40 {
            d.add_term(&format!("term{i:02}"));
        }
        let terms = d.prompt_terms();
        assert_eq!(terms.len(), CLEANUP_TERM_LIMIT);
    }
}
