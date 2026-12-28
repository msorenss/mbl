//! Which language a line of lyrics is in, by its small words. No model: a few dozen words for
//! each language, enough to choose how words are split into syllables. A song may change
//! language between its lines, as Philippine songs often do.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Language {
    English,
    Swedish,
    German,
    Tagalog,
    Cebuano,
    Waray,
    /// Another language, or too few words to tell.
    #[default]
    Unknown,
}

impl Language {
    /// The languages of the Philippines are close to each other, and sung in the same way.
    pub fn is_philippine(self) -> bool {
        matches!(self, Self::Tagalog | Self::Cebuano | Self::Waray)
    }
}

/// Words left out on purpose are small words in several of the languages ("in", "so", "at").
const WORDS: [(Language, &str); 6] = [
    (
        Language::English,
        "the and you my is it to of that we your for with are don't i'm it's you're not but this \
         when what just know they she there never have from like be do how if or i'll i've can't \
         where who her his their out up down could would been got",
    ),
    (
        Language::Swedish,
        "och jag är det att som på inte har med av vi kan när mig dig min din om vill här ett \
         ska bara mitt ditt dom där från aldrig så för åt hon oss nu någon vad allt säger",
    ),
    (
        Language::German,
        "ich und der das nicht ist du mir mich dich dir ein eine wir sie es auf mit wenn für wie \
         noch nur mein dein bist bin im zu kein hat uns doch aus wird sind schon immer",
    ),
    (
        Language::Tagalog,
        "ang mga sa ako ikaw ko mo ka na pa kung ng ay hindi pag ito aking akin iyong siya kita \
         rin din nang para kahit sana lahat natin naman lang wala mong kong sa'yo sayo 'yo ba \
         nga yan bakit walang ating",
    ),
    (
        Language::Cebuano,
        "ang mga sa ako ikaw ko mo ka na pa kung kay og ug nga dili kanimo imong akong ni unsa \
         gyud kini nako nimo ta tanan adunay didto diri siya imo wala lang gihigugma ikaw'y sila \
         kaayo karon wa",
    ),
    (
        Language::Waray,
        "mga ako ikaw ko ka na pa kay nga han ngan ha diri waray imo akon hin ini hiya nakon \
         nimo gud ngatanan aton iton kun amon adto an it",
    ),
];
const LANGUAGES: usize = WORDS.len();
/// Fewer small words than this in a song say too little.
const MIN_WORDS: usize = 3;
/// A song's language has at least this share of its words.
const MIN_SHARE: f32 = 0.08;

fn words_of(line: &str) -> impl Iterator<Item = String> {
    line.split(|c: char| !c.is_alphanumeric() && !matches!(c, '\'' | '’'))
        .filter(|word| !word.is_empty())
        .map(|word| word.to_lowercase().replace('’', "'"))
}

fn hits(line: &str) -> ([usize; LANGUAGES], usize) {
    let mut found = [0; LANGUAGES];
    let mut words = 0;
    for word in words_of(line) {
        words += 1;
        for (count, (_, known)) in found.iter_mut().zip(WORDS) {
            *count += usize::from(known.split_whitespace().any(|w| w == word));
        }
    }
    (found, words)
}

/// The language with the most words, and how many; `None` when two unlike ones are as many.
fn most(found: &[usize; LANGUAGES]) -> Option<(Language, usize)> {
    let top = *found.iter().max().filter(|n| **n > 0)?;
    let mut best = WORDS.iter().zip(found).filter(|(_, n)| **n == top).map(|((l, _), _)| *l);
    let first = best.next()?;
    best.all(|other| first.is_philippine() && other.is_philippine()).then_some((first, top))
}

/// The language of each line. A line that does not say has the song's.
pub fn of_lines<S: AsRef<str>>(lines: &[S]) -> Vec<Language> {
    let each: Vec<_> = lines.iter().map(|line| hits(line.as_ref())).collect();
    let mut all = [0; LANGUAGES];
    let mut words = 0;
    for (found, count) in &each {
        words += count;
        for (sum, n) in all.iter_mut().zip(found) {
            *sum += n;
        }
    }
    let song = of_song(&all, words);
    each.iter()
        .map(|(found, _)| match most(found) {
            // One word may be a name or a borrowed one.
            Some((line, n)) if n >= 2 => {
                let near = line.is_philippine() && song.is_philippine();
                if near { song } else { line }
            }
            _ => song,
        })
        .collect()
}

fn of_song(found: &[usize; LANGUAGES], words: usize) -> Language {
    match most(found) {
        Some((language, n)) if n >= MIN_WORDS && n as f32 >= MIN_SHARE * words as f32 => language,
        _ => Language::Unknown,
    }
}

/// The language most of the lines are in.
pub fn of_text(text: &str) -> Language {
    let (found, words) = hits(text);
    of_song(&found, words)
}

/// The share of the lines (0–1) that have small words of two unlike languages, for the pair
/// that shares the most. Songs that mix languages have some such lines; when most are, the
/// lines carry their translation.
pub fn mixed_lines<S: AsRef<str>>(lines: &[S]) -> f32 {
    let mut both = [[0_usize; LANGUAGES]; LANGUAGES];
    let mut all = 0;
    for line in lines {
        // Bit by bit which languages know each word.
        let known: Vec<usize> = words_of(line.as_ref())
            .map(|word| {
                let has = |(i, (_, known)): (usize, &(Language, &str))| {
                    usize::from(known.split_whitespace().any(|w| w == word)) << i
                };
                WORDS.iter().enumerate().map(has).sum()
            })
            .collect();
        if known.len() < 2 {
            continue;
        }
        all += 1;
        for (a, row) in both.iter_mut().enumerate() {
            for (b, count) in row.iter_mut().enumerate().skip(a + 1) {
                let only = |x: usize, y: usize| known.iter().any(|k| k >> x & 1 > k >> y & 1);
                *count += usize::from(only(a, b) && only(b, a));
            }
        }
    }
    let unlike = |a: usize, b: usize| !(WORDS[a].0.is_philippine() && WORDS[b].0.is_philippine());
    let most = (0..LANGUAGES)
        .flat_map(|a| (a + 1..LANGUAGES).map(move |b| (a, b)))
        .filter(|(a, b)| unlike(*a, *b))
        .map(|(a, b)| both[a][b])
        .max();
    most.unwrap_or(0) as f32 / all.max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use Language::*;

    #[test]
    fn small_words_tell_the_language() {
        for (text, language) in [
            ("The rain is over and you are not there with me", English),
            ("Jag går i regnet och det är inte långt till dig", Swedish),
            ("Ich gehe durch den Regen und du bist nicht bei mir", German),
            ("Ang ulan ay tapos na at hindi ka pa umuuwi, ikaw ang hanap ko", Tagalog),
            ("Ang ulan nihunong na ug dili ka mobalik kay layo ang imong balay", Cebuano),
            ("An uran waray na ngan diri ka na mabalik han akon balay", Waray),
            ("La lluvia ya se fue y no estás conmigo", Unknown),
            ("La la la, oh oh", Unknown),
            ("", Unknown),
        ] {
            assert_eq!(of_text(text), language, "{text}");
        }
    }

    #[test]
    fn a_song_may_change_language_between_its_lines() {
        let lines = [
            "Ang ulan ay tapos na at hindi ka pa umuuwi",
            "Baby, you know that the rain is over",
            "Mahal",
            "Ikaw ang hanap ko sa gabi",
        ];
        assert_eq!(of_lines(&lines), [Tagalog, English, Tagalog, Tagalog]);
        assert_eq!(of_lines::<&str>(&[]), []);
    }

    #[test]
    fn lines_with_their_translation_are_noticed() {
        let translated = [
            "Ang ulan ay tapos na (The rain is over)",
            "Hindi ka pa umuuwi (You are not home)",
            "Ikaw ang hanap ko (I look for you)",
        ];
        assert!(mixed_lines(&translated) > 0.9);
        let mixed = [
            "Ang ulan ay tapos na, baby",
            "And you know that the rain is over",
            "Ikaw ang the one ko",
            "Hindi ka pa umuuwi sa bahay",
        ];
        assert!(mixed_lines(&mixed) < 0.3);
        assert_eq!(mixed_lines::<&str>(&[]), 0.0);
    }
}
