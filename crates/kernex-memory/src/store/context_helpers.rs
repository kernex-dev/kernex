//! Helper functions for context building: system prompt composition,
//! language detection, and relative time formatting.

use super::context::format_user_profile;

/// Parameters for building a dynamic system prompt.
#[allow(clippy::type_complexity)]
pub(super) struct SystemPromptContext<'a> {
    pub base_rules: &'a str,
    pub facts: &'a [(String, String)],
    pub summaries: &'a [(String, String)],
    pub recall: &'a [crate::types::MessageRow],
    pub pending_tasks: &'a [(String, String, String, Option<String>, String, String)],
    pub outcomes: &'a [(i32, String, String, String)],
    pub lessons: &'a [(String, String, String)],
    pub language: &'a str,
    /// A summary of the oldest messages, made when the history overflowed.
    pub compact_summary: Option<&'a str>,
}

/// Build a dynamic system prompt: the base rules, then everything recalled
/// from memory inside one block marked as reference data
/// ([`super::recalled`]), then the language instruction.
pub(super) fn build_system_prompt(ctx: &SystemPromptContext<'_>) -> String {
    let mut prompt = String::from(ctx.base_rules);
    prompt.push_str(&super::recalled::block(&recalled_sections(ctx)));
    instructions(&mut prompt, ctx);
    prompt
}

/// The sections recalled from memory, each starting with a blank line.
fn recalled_sections(ctx: &SystemPromptContext<'_>) -> String {
    let mut prompt = String::new();

    if let Some(summary) = ctx.compact_summary {
        prompt.push_str("\n\n[Earlier conversation summary]\n");
        prompt.push_str(summary);
    }

    let profile = format_user_profile(ctx.facts);
    if !profile.is_empty() {
        prompt.push_str("\n\n");
        prompt.push_str(&profile);
    }

    if !ctx.summaries.is_empty() {
        prompt.push_str("\n\nRecent conversation history:");
        for (summary, timestamp) in ctx.summaries {
            prompt.push_str(&format!("\n- [{timestamp}] {summary}"));
        }
    }

    if !ctx.recall.is_empty() {
        prompt.push_str("\n\nRelated past context:");
        for row in ctx.recall {
            let truncated = if row.content.len() > 200 {
                let boundary = kernex_core::utf8::floor_char_boundary(&row.content, 200);
                format!("{}...", &row.content[..boundary])
            } else {
                row.content.clone()
            };
            let ts = crate::types::format_sqlite_timestamp(row.timestamp);
            prompt.push_str(&format!("\n- [{ts}] User: {truncated}"));
        }
    }

    if !ctx.pending_tasks.is_empty() {
        prompt.push_str("\n\nUser's scheduled tasks:");
        for (id, desc, due_at, repeat, task_type, project) in ctx.pending_tasks {
            let r = repeat.as_deref().unwrap_or("once");
            let type_badge = if task_type == "action" {
                " [action]"
            } else {
                ""
            };
            let project_badge = if project.is_empty() {
                String::new()
            } else {
                format!(" ({project})")
            };
            prompt.push_str(&format!(
                "\n- [{id_short}] {desc}{type_badge}{project_badge} (due: {due_at}, {r})",
                id_short = &id[..8.min(id.len())]
            ));
        }
    }

    if !ctx.lessons.is_empty() {
        prompt.push_str("\n\nLearned behavioral rules:");
        for (domain, rule, project) in ctx.lessons {
            if project.is_empty() {
                prompt.push_str(&format!("\n- [{domain}] {rule}"));
            } else {
                prompt.push_str(&format!("\n- [{domain}] ({project}) {rule}"));
            }
        }
    }

    if !ctx.outcomes.is_empty() {
        prompt.push_str("\n\nRecent outcomes:");
        let now = chrono::Utc::now();
        for (score, domain, lesson, timestamp) in ctx.outcomes {
            let ago = format_relative_time(timestamp, &now);
            let sign = if *score > 0 {
                "+"
            } else if *score < 0 {
                "-"
            } else {
                "~"
            };
            prompt.push_str(&format!("\n- [{sign}] {domain}: {lesson} ({ago})"));
        }
    }

    prompt
}

/// The runtime's own instructions after the recalled block.
fn instructions(prompt: &mut String, ctx: &SystemPromptContext<'_>) {
    // The language can come from a stored fact, and these lines are outside
    // the recalled block: only a plain language name goes in.
    let language = if is_language_name(ctx.language) {
        ctx.language
    } else {
        "English"
    };
    prompt.push_str(&format!(
        "\n\nIMPORTANT: Answer in the language of the user's current message. \
         If that is unclear, respond in {language}."
    ));
}

/// Whether `name` reads as a language name, at most 32 characters: one or
/// two words of letters, each at most two parts joined by a hyphen
/// ("Spanish", "Norwegian Bokmål", "Serbo-Croatian"), or a language tag
/// ("pt-BR", "zh_Hant_TW"), optionally followed by up to two such words in
/// parentheses ("Chinese (Traditional, Taiwan)"). This narrows what a
/// stored value can say outside the recalled block; a short phrase of
/// letters still passes.
fn is_language_name(name: &str) -> bool {
    let letters = |word: &str| {
        let parts: Vec<&str> = word.split('-').collect();
        parts.len() <= 2
            && parts
                .iter()
                .all(|part| !part.is_empty() && part.chars().all(char::is_alphabetic))
    };
    fn words(text: &str) -> Vec<&str> {
        text.split(' ').collect()
    }
    let (main, region) = match name.split_once(" (") {
        Some((main, rest)) => match rest.strip_suffix(')') {
            Some(region) => (main, Some(region)),
            None => return false,
        },
        None => (name, None),
    };
    let tag = |text: &str| {
        let parts: Vec<&str> = text.split(['-', '_']).collect();
        (2..=3).contains(&parts.len())
            && (2..=3).contains(&parts[0].len())
            && parts[0].chars().all(|c| c.is_ascii_alphabetic())
            && parts[1..].iter().all(|part| {
                (2..=4).contains(&part.len()) && part.chars().all(|c| c.is_ascii_alphanumeric())
            })
    };
    let main_ok = tag(main) || {
        let main = words(main);
        main.len() <= 2 && main.iter().all(|word| letters(word))
    };
    let region_ok = region.is_none_or(|region| {
        let region = words(region);
        region.len() <= 2
            && region
                .iter()
                .all(|word| letters(word.strip_suffix(',').unwrap_or(word)))
    });
    name.chars().count() <= 32 && main_ok && region_ok
}

/// Detect the most likely language of a text using stop-word heuristics.
pub fn detect_language(text: &str) -> &'static str {
    let lower = text.to_lowercase();

    let languages: &[(&str, &[&str])] = &[
        (
            "Spanish",
            &[
                " que ", " por ", " para ", " como ", " con ", " una ", " los ", " las ", " del ",
                " pero ", "hola", "gracias", "necesito", "quiero", "puedes",
            ],
        ),
        (
            "Portuguese",
            &[
                " que ", " com ", " para ", " uma ", " dos ", " das ", " não ", " mais ", " tem ",
                " isso ", "olá", "obrigado", "preciso", "você",
            ],
        ),
        (
            "French",
            &[
                " que ", " les ", " des ", " une ", " est ", " pas ", " pour ", " dans ", " avec ",
                " sur ", "bonjour", "merci", " je ", " nous ",
            ],
        ),
        (
            "German",
            &[
                " und ", " der ", " die ", " das ", " ist ", " nicht ", " ein ", " eine ", " ich ",
                " auf ", " mit ", " für ", " den ", "hallo",
            ],
        ),
        (
            "Italian",
            &[
                " che ", " per ", " con ", " una ", " gli ", " non ", " sono ", " della ", " nel ",
                " questo ", "ciao", "grazie", " io ", " anche ",
            ],
        ),
        (
            "Dutch",
            &[
                " de ", " het ", " een ", " van ", " en ", " niet ", " dat ", " met ", " voor ",
                " zijn ", " ook ", " maar ", "hallo", " ik ",
            ],
        ),
        (
            "Russian",
            &[
                " и ",
                " в ",
                " не ",
                " на ",
                " что ",
                " это ",
                " как ",
                " но ",
                " от ",
                " по ",
                "привет",
                "спасибо",
                " мне ",
                " для ",
            ],
        ),
    ];

    let mut best = "English";
    let mut best_score = 0usize;

    for (lang, words) in languages {
        let score = words.iter().filter(|w| lower.contains(**w)).count();
        if score > best_score {
            best_score = score;
            best = lang;
        }
    }

    let word_count = lower.split_whitespace().count();
    let threshold = if word_count <= 3 { 1 } else { 2 };
    if best_score >= threshold {
        best
    } else {
        "English"
    }
}

/// Format a UTC timestamp as a relative time string (e.g., "3h ago", "1d ago").
fn format_relative_time(timestamp: &str, now: &chrono::DateTime<chrono::Utc>) -> String {
    let parsed = chrono::NaiveDateTime::parse_from_str(timestamp, "%Y-%m-%d %H:%M:%S")
        .ok()
        .map(|dt| dt.and_utc());
    match parsed {
        Some(ts) => {
            let diff = *now - ts;
            let minutes = diff.num_minutes();
            if minutes < 60 {
                format!("{minutes}m ago")
            } else if minutes < 1440 {
                format!("{}h ago", minutes / 60)
            } else {
                format!("{}d ago", minutes / 1440)
            }
        }
        None => timestamp.to_string(),
    }
}
