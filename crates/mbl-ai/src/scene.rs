//! What a vision model is asked about a frame: the question (an administrator may change it)
//! and, when allowed, what the library knows about the title, so a sentence can say "a space
//! station" instead of "a room". The context is marked as coming from the library so the model
//! still describes the picture.

use std::sync::RwLock;

/// The question when an administrator has not written their own.
pub const DEFAULT_SCENE_PROMPT: &str = "Describe this frame from a film in one or two short \
sentences: who is there (without guessing names), where they are and what they are doing. Start \
with what is happening, not with words about the image.";

/// Longest question kept (characters).
pub const MAX_PROMPT_CHARS: usize = 1000;
const MAX_SUMMARY_CHARS: usize = 300;
const MAX_CHARACTERS: usize = 8;

/// How scene questions are put.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneSettings {
    /// The administrator's own question; `None` for [`DEFAULT_SCENE_PROMPT`].
    pub prompt: Option<String>,
    /// Add title, year, genres and a short plot.
    pub metadata: bool,
    /// Also add the characters and who plays them (small models may name the wrong person).
    pub characters: bool,
}

impl Default for SceneSettings {
    fn default() -> Self {
        Self { prompt: None, metadata: true, characters: false }
    }
}

static SETTINGS: RwLock<Option<SceneSettings>> = RwLock::new(None);

pub fn set_scene_settings(settings: SceneSettings) {
    if let Ok(mut slot) = SETTINGS.write() {
        *slot = Some(settings);
    }
}

pub fn scene_settings() -> SceneSettings {
    SETTINGS.read().ok().and_then(|s| s.clone()).unwrap_or_default()
}

/// What the library knows about the title being watched.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SceneContext {
    pub title: String,
    pub year: Option<i64>,
    /// For an episode: the show's name, and season and episode numbers.
    pub show: Option<String>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub genres: Vec<String>,
    pub summary: Option<String>,
    /// (character, actor), in billing order.
    pub characters: Vec<(String, String)>,
}

/// `text` cut to at most `max` characters, at the last full sentence when there is one.
fn shorten(text: &str, max: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= max {
        return text;
    }
    let cut: String = text.chars().take(max).collect();
    match cut.rfind(['.', '!', '?']) {
        Some(end) if end > max / 3 => cut[..=end].to_owned(),
        _ => format!("{}…", cut.trim_end()),
    }
}

/// Quotes and line breaks in library text cannot end the context early.
fn plain(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c == '"' {
                '\''
            } else if c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// The full question for one frame.
pub fn scene_prompt(settings: &SceneSettings, context: Option<&SceneContext>) -> String {
    let question = settings
        .prompt
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| p.chars().take(MAX_PROMPT_CHARS).collect::<String>())
        .unwrap_or_else(|| DEFAULT_SCENE_PROMPT.to_owned());
    let Some(ctx) = context.filter(|c| settings.metadata && !c.title.trim().is_empty()) else {
        return question;
    };
    let mut about = match (&ctx.show, ctx.season, ctx.episode) {
        (Some(show), Some(s), Some(e)) => {
            format!("\"{}\", season {s} episode {e} of \"{}\"", plain(&ctx.title), plain(show))
        }
        (Some(show), _, _) => format!("\"{}\" from \"{}\"", plain(&ctx.title), plain(show)),
        _ => format!("\"{}\"", plain(&ctx.title)),
    };
    if let Some(year) = ctx.year {
        about.push_str(&format!(" ({year})"));
    }
    if !ctx.genres.is_empty() {
        about.push_str(&format!(", {}", plain(&ctx.genres.join(", ")).to_lowercase()));
    }
    let mut lines = vec![format!("This frame is from {about}.")];
    if let Some(summary) = ctx.summary.as_deref().filter(|s| !s.trim().is_empty()) {
        lines.push(format!("Plot: {}", plain(&shorten(summary, MAX_SUMMARY_CHARS))));
    }
    let mut question = question;
    if settings.characters && !ctx.characters.is_empty() {
        let list: Vec<String> = ctx
            .characters
            .iter()
            .take(MAX_CHARACTERS)
            .map(|(character, actor)| format!("{} ({})", plain(character), plain(actor)))
            .collect();
        lines.push(format!("Characters: {}.", list.join(", ")));
        lines.push("Name a character only when you are sure it is them.".to_owned());
        if settings.prompt.is_none() {
            question = question.replace(" (without guessing names)", "");
        }
    }
    format!(
        "{question}\n\nWhat the library says about the title (not from the picture; use it only \
         to understand the setting):\n{}",
        lines.join("\n")
    )
}

/// Openings that say nothing about the scene ("Based on the provided image, …"). Matched
/// without regard to case, longest first.
const FILLER_OPENINGS: &[&str] = &[
    "based on the provided image",
    "based on the image provided",
    "based on the given image",
    "based on the image",
    "based on this image",
    "based on the frame",
    "from the provided image",
    "from the image",
    "according to the image",
    "looking at the image",
    "in the provided image",
    "in this image",
    "in the image",
    "in this frame",
    "in the frame",
    "in this scene",
    "in the scene",
    "this image shows",
    "the image shows",
    "this image depicts",
    "the image depicts",
    "the image features",
    "this frame shows",
    "the frame shows",
    "the scene shows",
    "the picture shows",
    "this is an image of",
    "this is a frame of",
    "this is a frame from a film showing",
    "this is a frame from a film",
    "this is a still of",
];

/// The vision model's sentence without a filler opening such as "Based on the provided image,"
/// or "The image shows": what is left starts with a capital letter. Text that is nothing but
/// filler, or has none, comes back unchanged.
pub fn strip_filler(text: &str) -> String {
    let mut rest = text.trim();
    loop {
        let lower = rest.to_lowercase();
        let Some(opening) = FILLER_OPENINGS.iter().find(|o| {
            lower.starts_with(*o)
                && lower[o.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric())
        }) else {
            break;
        };
        // Lowercasing keeps byte lengths for these ASCII openings.
        let after = rest[opening.len()..]
            .trim_start_matches(|c: char| c == ',' || c == ':' || c == ';' || c == '-' || c == '—')
            .trim_start();
        let after = after
            .strip_prefix("that ")
            .or_else(|| after.strip_prefix("there is "))
            .or_else(|| after.strip_prefix("there are "))
            .unwrap_or(after);
        if after.is_empty() {
            return text.trim().to_owned();
        }
        rest = after;
    }
    let mut chars = rest.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heat() -> SceneContext {
        SceneContext {
            title: "Heat".into(),
            year: Some(1995),
            genres: vec!["Crime".into(), "Drama".into()],
            summary: Some("A group of high-end professional thieves start to feel the heat from the LAPD. A detective tracks them.".into()),
            characters: vec![("Vincent Hanna".into(), "Al Pacino".into())],
            ..Default::default()
        }
    }

    #[test]
    fn default_question_without_context() {
        let s = SceneSettings::default();
        assert_eq!(scene_prompt(&s, None), DEFAULT_SCENE_PROMPT);
        let off = SceneSettings { metadata: false, ..s };
        assert_eq!(scene_prompt(&off, Some(&heat())), DEFAULT_SCENE_PROMPT);
    }

    #[test]
    fn adds_title_year_genres_and_plot_but_not_characters_by_default() {
        let p = scene_prompt(&SceneSettings::default(), Some(&heat()));
        assert!(p.starts_with(DEFAULT_SCENE_PROMPT), "{p}");
        assert!(p.contains("This frame is from \"Heat\" (1995), crime, drama."), "{p}");
        assert!(p.contains("Plot: A group of high-end"), "{p}");
        assert!(!p.contains("Pacino"), "{p}");
    }

    #[test]
    fn characters_when_allowed_and_episode_wording() {
        let s = SceneSettings { characters: true, ..Default::default() };
        let p = scene_prompt(&s, Some(&heat()));
        assert!(p.contains("Characters: Vincent Hanna (Al Pacino)."), "{p}");
        assert!(!p.contains("without guessing names"), "{p}");
        let ep = SceneContext {
            title: "Pilot".into(),
            show: Some("The \"Office\"".into()),
            season: Some(1),
            episode: Some(1),
            ..Default::default()
        };
        let p = scene_prompt(&SceneSettings::default(), Some(&ep));
        assert!(p.contains("\"Pilot\", season 1 episode 1 of \"The 'Office'\""), "{p}");
    }

    #[test]
    fn own_question_and_long_plots() {
        let s =
            SceneSettings { prompt: Some("  Beskriv bilden kort.  ".into()), ..Default::default() };
        let long = SceneContext {
            title: "X".into(),
            summary: Some("Word. ".repeat(200)),
            ..Default::default()
        };
        let p = scene_prompt(&s, Some(&long));
        assert!(p.starts_with("Beskriv bilden kort.\n"), "{p}");
        let plot = p.lines().find(|l| l.starts_with("Plot: ")).unwrap();
        assert!(plot.chars().count() <= MAX_SUMMARY_CHARS + 6, "{plot}");
        assert!(plot.ends_with('.'));
    }

    #[test]
    fn filler_openings_are_removed() {
        assert_eq!(
            strip_filler("Based on the provided image, a man in a coat stands by a car."),
            "A man in a coat stands by a car."
        );
        assert_eq!(
            strip_filler("The image shows two women talking in a kitchen."),
            "Two women talking in a kitchen."
        );
        assert_eq!(
            strip_filler("In this image, there are three soldiers on a beach."),
            "Three soldiers on a beach."
        );
        assert_eq!(
            strip_filler("Based on the image provided, in the frame: a dog runs."),
            "A dog runs."
        );
        assert_eq!(strip_filler("A man stands."), "A man stands.");
        // Only whole words: "Inside" is not "In".
        assert_eq!(
            strip_filler("In the imagery of war, men run."),
            "In the imagery of war, men run."
        );
        assert_eq!(strip_filler("The image shows"), "The image shows");
    }
}
