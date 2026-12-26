//! Word lists from files or pasted text (SPEC §3.4): frequency lists, cleaned for the quick check and the sweep, and lists of
//! words to mark as known.

use crate::LanguageDef;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// The most words of a frequency list that are used. Beyond this, lists are mostly names and mistakes.
pub const MAX_LISTED: usize = 50_000;
/// A shorter list can't tell how many words someone knows.
pub const MIN_LISTED: usize = 500;
/// Longer entries in a list of words are sentences.
const MAX_TERM_WORDS: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub text: String,
    /// Term key (§5.3).
    pub key: String,
    pub word_count: usize,
}

/// A cleaned frequency list, most common first: a word's rank is its index.
#[derive(Debug, Clone, Default)]
pub struct FrequencyList {
    pub words: Vec<Listed>,
    pub dropped: Dropped,
}

/// Entries left out of a frequency list, by reason.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dropped {
    /// Numbers, symbols, letters the language doesn't have, several words.
    pub not_words: usize,
    /// Written only with a capital, in a list that has both.
    pub names: usize,
    /// The same word again; its count is added to the first.
    pub repeated: usize,
    /// In none of the installed dictionaries, or only as a name.
    pub unlisted: usize,
}

/// The words of a pasted or imported list, in its order.
#[derive(Debug, Clone, Default)]
pub struct WordList {
    pub words: Vec<Listed>,
    /// Lines without a usable word.
    pub skipped: usize,
    pub repeated: usize,
}

/// One word of the language and nothing else, in the form the app stores it.
fn single_word(lang: &LanguageDef, word: &str) -> Option<Listed> {
    let tokens = lang.tokenize_flat(word);
    let [token] = tokens.as_slice() else { return None };
    // Languages written in their own script: a word in Latin letters is from another language.
    if !token.is_word || (lang.cacheable() && word.is_ascii()) {
        return None;
    }
    let info = lang.term_info(word)?;
    Some(Listed { text: info.display, key: info.key, word_count: info.word_count })
}

/// Three of the same letter in a row: noooo, aaah.
fn drawn_out(word: &str) -> bool {
    let c: Vec<char> = word.chars().collect();
    c.windows(3).any(|w| w[0] == w[1] && w[1] == w[2])
}

fn number(s: &str) -> Option<u64> {
    s.replace(['.', ',', '_'], "").parse().ok()
}

/// A list of `word count` lines (also with tabs, commas or a rank in front; without counts, in order of frequency), cleaned.
/// Fails if hardly anything is left, as when the file is something else.
pub fn read_frequency(text: &str, lang: &LanguageDef) -> crate::Result<FrequencyList> {
    let mut raw: Vec<(&str, Option<u64>)> = vec![];
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts = line.split(|c: char| c.is_whitespace() || c == ',' || c == ';').map(|p| p.trim_matches('"')).filter(|p| !p.is_empty());
        let (mut word, mut count) = (None, None);
        for p in parts {
            match number(p) {
                Some(n) => count = Some(n),
                None if word.is_none() => word = Some(p),
                None => {}
            }
        }
        raw.push((word.unwrap_or(""), count));
    }
    let counted = raw.iter().filter(|r| r.1.is_some()).count() * 2 > raw.len();
    if counted {
        raw.retain(|r| r.1.is_some()); // a line of headings
        raw.sort_by_key(|r| std::cmp::Reverse(r.1));
    }

    let capital = |w: &str| w.chars().next().is_some_and(char::is_uppercase);
    // Names can be told by their capital only where ordinary words have none: in a list with both, that isn't of a language
    // that writes all nouns so.
    let capitals = raw.iter().take(5000).filter(|r| capital(r.0)).count();
    let cased = capitals > 0 && capitals * 5 < raw.len().min(5000);
    let lower: HashSet<&str> = if cased { raw.iter().map(|r| r.0).filter(|w| !capital(w)).collect() } else { HashSet::new() };

    let mut list = FrequencyList::default();
    let mut seen: HashMap<String, (usize, u64)> = HashMap::new();
    let mut counts: Vec<u64> = vec![];
    for (i, (word, count)) in raw.iter().enumerate() {
        if list.words.len() >= MAX_LISTED {
            break;
        }
        // Single letters are words only among the most common (y, a, o); further on they are initials.
        let letter = !lang.cacheable() && i >= 100 && word.chars().count() == 1;
        let Some(w) = Some(word).filter(|w| !letter && !drawn_out(w)).and_then(|w| single_word(lang, w)) else {
            list.dropped.not_words += 1;
            continue;
        };
        // No name is among the 100 most common words, but a word that mostly starts sentences may be.
        if cased && i >= 100 && capital(word) && !lower.contains(word.to_lowercase().as_str()) {
            list.dropped.names += 1;
            continue;
        }
        if let Some((at, _)) = seen.get(&w.key) {
            counts[*at] += count.unwrap_or(0);
            list.dropped.repeated += 1;
            continue;
        }
        seen.insert(w.key.clone(), (list.words.len(), 0));
        counts.push(count.unwrap_or(0));
        // As in the middle of a sentence; the names are gone already.
        let text = if cased && capital(&w.text) { w.text.to_lowercase() } else { w.text };
        list.words.push(Listed { text, ..w });
    }
    if counted {
        let mut order: Vec<usize> = (0..counts.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(counts[i]));
        list.words = order.into_iter().map(|i| list.words[i].clone()).collect();
    }
    match list.words.len() {
        n if n < MIN_LISTED => Err(crate::Error::Import(format!(
            "this is not a frequency list the app can use: it needs one word per line with how often it occurs, and at least {MIN_LISTED} different {} words (found {n})",
            lang.name
        ))),
        _ => Ok(list),
    }
}

impl FrequencyList {
    /// How it is kept on disk: words only, in order.
    pub fn to_text(&self) -> String {
        self.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join("\n")
    }

    /// Drop the words that no installed dictionary has: names, foreign words, misspellings. `as_word` and `as_any` say for each
    /// word whether a dictionary has it as an ordinary word (without a capital) or in any way. Does nothing if the dictionaries
    /// miss many of the most common words, since they then say little about the others.
    pub fn keep_listed(&mut self, as_word: &[bool], as_any: &[bool]) {
        let top = self.words.len().min(1000);
        let share = |v: &[bool]| v[..top].iter().filter(|b| **b).count() as f64 / top.max(1) as f64;
        if share(as_any) < 0.7 {
            return;
        }
        // German writes its nouns with a capital, so there it is no sign of a name.
        let keep = if share(as_word) > 0.92 * share(as_any) { as_word } else { as_any };
        let before = self.words.len();
        let mut i = 0;
        self.words.retain(|_| {
            i += 1;
            keep[i - 1]
        });
        self.dropped.unlisted += before - self.words.len();
    }
}

/// The learner's own frequency lists: `<data>/wordlists/<language>.txt`, cleaned, and what is shown about it in `.json`. They stay on
/// this device.
pub mod own {
    use super::*;
    use std::fs;
    use std::path::{Path, PathBuf};

    #[derive(Debug, Clone, Serialize, serde::Deserialize)]
    pub struct About {
        /// File name.
        pub name: String,
    }

    fn path(data: &Path, language: &str, ending: &str) -> PathBuf {
        data.join("wordlists").join(format!("{language}.{ending}"))
    }

    pub fn find(data: &Path, language: &str) -> Option<(PathBuf, About)> {
        let about = serde_json::from_slice(&fs::read(path(data, language, "json")).ok()?).ok()?;
        Some((path(data, language, "txt"), about)).filter(|f| f.0.is_file())
    }

    /// Check and keep a list. A bad one leaves the one before it in place.
    pub fn keep(data: &Path, lang: &LanguageDef, name: &str, bytes: &[u8]) -> crate::Result<()> {
        let list = read_frequency(&crate::cues::decode(bytes), lang)?;
        let io = |e: std::io::Error| crate::Error::Import(e.to_string());
        fs::create_dir_all(data.join("wordlists")).map_err(io)?;
        let new = path(data, &lang.id, "new");
        fs::write(&new, list.to_text()).map_err(io)?;
        fs::rename(new, path(data, &lang.id, "txt")).map_err(io)?;
        fs::write(path(data, &lang.id, "json"), serde_json::to_vec(&About { name: name.into() }).unwrap_or_default()).map_err(io)
    }

    pub fn forget(data: &Path, language: &str) {
        for ending in ["json", "txt"] {
            let _ = fs::remove_file(path(data, language, ending));
        }
    }
}

const WORD_HEADINGS: &[&str] = &["word", "words", "term", "expression", "text", "vocab", "vocabulary", "phrase", "front", "palabra", "término", "lemma", "form", "単語", "단어"];

/// Split a line of CSV; quotes may hold the delimiter and doubled quotes.
fn fields(line: &str, delimiter: char) -> Vec<String> {
    let (mut out, mut now, mut quoted) = (vec![], String::new(), false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                now.push('"');
                chars.next();
            }
            '"' if quoted || now.trim().is_empty() => quoted = !quoted,
            c if c == delimiter && !quoted => out.push(std::mem::take(&mut now)),
            c => now.push(c),
        }
    }
    out.push(now);
    out
}

/// Words to mark, from pasted text or a file: one per line, or a table (tabs, commas, semicolons) with a column of words, by its
/// heading or else the first. A single line of words separated by commas works too.
pub fn read_words(text: &str, lang: &LanguageDef) -> WordList {
    let lines: Vec<&str> = text
        .trim_start_matches('\u{feff}')
        .split(['\n', '\r'])
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .collect();
    let heading = |f: &str| WORD_HEADINGS.contains(&f.trim().to_lowercase().as_str());
    let most = |d: char| lines.iter().filter(|l| l.contains(d)).count() * 5 >= lines.len() * 4;
    let delimiter = ['\t', ';', ','].into_iter().find(|d| {
        lines.first().is_some_and(|l| l.contains(*d) && fields(l, *d).iter().any(|f| heading(f))) || (!lines.is_empty() && most(*d))
    });
    let mut entries: Vec<String> = match delimiter {
        Some(d) if lines.len() == 1 => fields(lines[0], d),
        Some(d) => {
            let head = fields(lines[0], d);
            let column = head.iter().position(|f| heading(f));
            lines.iter().skip(usize::from(column.is_some())).map(|l| fields(l, d).into_iter().nth(column.unwrap_or(0)).unwrap_or_default()).collect()
        }
        None => lines.iter().map(|l| l.trim().trim_matches('"').to_string()).collect(),
    };
    if delimiter.is_none() && entries.len() > 1 && heading(&entries[0]) {
        entries.remove(0);
    }

    let mut list = WordList::default();
    let mut seen = HashSet::new();
    for e in &entries {
        // A frequency list works here too: leave its numbers out.
        let words: Vec<&str> = e.split_whitespace().filter(|w| number(w).is_none()).collect();
        let term = words.join(" ");
        let term = term.trim_matches(|c: char| !c.is_alphanumeric());
        match lang.term_info(term).filter(|t| t.word_count <= MAX_TERM_WORDS) {
            None => list.skipped += 1,
            Some(t) if !seen.insert(t.key.clone()) => list.repeated += 1,
            Some(t) => list.words.push(Listed { text: t.display, key: t.key, word_count: t.word_count }),
        }
    }
    // A list typed in capitals: as the words are in a text. A few in capitals among others are abbreviations.
    let capitals = |w: &Listed, least: usize| w.text.chars().filter(|c| c.is_alphabetic()).count() >= least && w.text != w.text.to_lowercase() && w.text == w.text.to_uppercase();
    if list.words.iter().filter(|w| capitals(w, 2)).count() * 2 > list.words.len() {
        for w in list.words.iter_mut().filter(|w| capitals(w, 1)) {
            w.text = w.text.to_lowercase();
        }
    }
    list
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn spanish() -> LanguageDef {
        LanguageDef::from_manifest(include_str!("../../../extensions/lang-es/extension.json")).unwrap()
    }

    /// Forms of made verbs and nouns: a few thousand Spanish-looking words for tests, most common first.
    pub fn many_forms() -> Vec<String> {
        let stems = "habl llam mir trabaj viaj cant compr busc lleg pas qued dej llev encontr pens cuid descans estudi cocin escuch prepar visit \
            termin mand camin baj cort limpi pint nad salud ayud contest gan gast llor mont olvid pregunt rob salt tom us vigil dibuj empuj \
            grit invit levant maltrat molest necesit odi particip respir separ tir transform adelant borr calm dud entreg fum guard imagin juzg";
        let ends = "o as a amos áis an é aste ó amos asteis aron aba abas ábamos abais aban aré arás ará aremos aréis arán aría arías aríamos \
            arían e es emos éis en ara aras áramos aran ando ado ada ados adas ar arlo arla arme arse ador adora adores";
        let mut out: Vec<String> = vec![];
        for e in ends.split_whitespace() {
            for s in stems.split_whitespace() {
                let w = format!("{s}{e}");
                if !out.contains(&w) {
                    out.push(w);
                }
            }
        }
        out
    }

    pub fn frequency() -> FrequencyList {
        let text: String = many_forms().iter().enumerate().map(|(i, w)| format!("{w} {}\n", 900_000 / (i + 1))).collect();
        read_frequency(&text, &spanish()).unwrap()
    }

    fn texts(v: &[Listed]) -> Vec<&str> {
        v.iter().map(|w| w.text.as_str()).collect()
    }

    #[test]
    fn a_frequency_list_is_cleaned_and_ordered() {
        let mut text = String::from("\u{feff}word count\r\nQue 500000\r\ny 400000\r\n1.234 300000\r\nmaría 5000\r\nJuan 4000\r\nque 100\r\nx-ray2 90\r\n");
        for (i, w) in many_forms().iter().enumerate() {
            text += &format!("{w} {}\r\n", 90_000 - i);
        }
        text += "привет 80\r\nnooooo 70\r\nb 60\r\nCasa 50\r\ncasa 40\r\n";
        let list = read_frequency(&text, &spanish()).unwrap();
        assert_eq!(texts(&list.words)[..3], ["que", "y", "hablo"]);
        let last = texts(&list.words);
        assert_eq!(last.last(), Some(&"casa"));
        assert!(!last.contains(&"Juan") && !last.contains(&"b") && last.contains(&"maría"));
        assert_eq!(list.dropped, Dropped { not_words: 5, names: 1, repeated: 2, unlisted: 0 });
        // Kept as text and read again, it is the same list.
        let again = read_frequency(&list.to_text(), &spanish()).unwrap();
        assert_eq!(again.words, list.words);
    }

    #[test]
    fn other_layouts_of_frequency_lists() {
        let forms = many_forms();
        let lines = |f: &dyn Fn(usize, &str) -> String| forms.iter().enumerate().map(|(i, w)| f(i, w)).collect::<Vec<_>>().join("\n");
        for text in [
            lines(&|i, w| format!("{w}\t{}", 9999 - i)),
            lines(&|i, w| format!("{},{w},{}", i + 1, 9999 - i)),
            lines(&|_, w| w.to_string()),
        ] {
            assert_eq!(read_frequency(&text, &spanish()).unwrap().words[1].text, forms[1]);
        }
        let error = read_frequency("hola 5\nadiós 3\n", &spanish()).unwrap_err().to_string();
        assert!(error.contains("found 2"), "{error}");
    }

    #[test]
    fn words_no_dictionary_has_are_dropped_if_the_dictionaries_are_good() {
        let list = frequency();
        let n = list.words.len();
        let all = vec![true; n];
        let but = |odd: usize| (0..n).map(|i| i != odd).collect::<Vec<_>>();
        let mut l = list.clone();
        l.keep_listed(&but(7), &all);
        assert_eq!((l.words.len(), l.dropped.unlisted), (n - 1, 1), "only with a capital: a name");
        let mut l = list.clone();
        let nouns: Vec<bool> = (0..n).map(|i| i % 4 != 0).collect();
        l.keep_listed(&nouns, &but(7));
        assert_eq!(l.words.len(), n - 1, "German nouns stay");
        let mut l = list.clone();
        l.keep_listed(&vec![false; n], &nouns.iter().map(|b| !b).collect::<Vec<_>>());
        assert_eq!(l.words.len(), n, "a small dictionary says nothing");
    }

    #[test]
    fn the_learners_own_list_is_kept_and_a_bad_one_refused() {
        let data = std::env::temp_dir().join(format!("alst-wordlist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let es = spanish();
        assert!(own::find(&data, "es").is_none());
        let text: String = many_forms().iter().enumerate().map(|(i, w)| format!("{w} {}\r\n", 9999 - i)).collect();
        own::keep(&data, &es, "es_50k.txt", text.as_bytes()).unwrap();
        assert!(own::keep(&data, &es, "bad.txt", b"hola").is_err());
        let (path, about) = own::find(&data, "es").unwrap();
        assert_eq!(about.name, "es_50k.txt");
        let again = read_frequency(&std::fs::read_to_string(path).unwrap(), &es).unwrap();
        assert_eq!(again.words.len(), many_forms().len());
        own::forget(&data, "es");
        assert!(own::find(&data, "es").is_none());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_pasted_list_in_capitals_is_stored_as_words_are_in_a_text() {
        let words = |text: &str| read_words(text, &spanish()).words.into_iter().map(|w| w.text).collect::<Vec<_>>();
        assert_eq!(words("ÁRBOL\nPOR FAVOR\nY\ncasa\nQUÉ"), ["árbol", "por favor", "y", "casa", "qué"]);
        assert_eq!(words("casa\nADN\nMadrid"), ["casa", "ADN", "Madrid"], "abbreviations and names stay");
    }

    #[test]
    fn pasted_words_one_per_line() {
        let list = read_words("\u{feff}Árbol\r\n\r\n  casa  \r\nCASA\r\npor favor\r\n1234\r\n¿qué?\r\n\"perro\"\r\nque 500\r\n", &spanish());
        assert_eq!(texts(&list.words), ["Árbol", "casa", "por favor", "qué", "perro", "que"]);
        assert_eq!(list.words[0].key, "árbol");
        assert_eq!((list.skipped, list.repeated), (1, 1));
        assert_eq!(texts(&read_words("casa, perro, gato", &spanish()).words), ["casa", "perro", "gato"]);
        assert_eq!(texts(&read_words("word\ncasa\n", &spanish()).words), ["casa"]);
        assert!(read_words(" \n", &spanish()).words.is_empty());
        let sentence = read_words("Ayer fui a la tienda con mi hermana mayor\ncasa", &spanish());
        assert_eq!((texts(&sentence.words), sentence.skipped), (vec!["casa"], 1));
    }

    #[test]
    fn tables_with_a_column_of_words() {
        let es = spanish();
        assert_eq!(texts(&read_words("status,Term,translation\n1,casa,\"house, home\"\n5,\"a, b\",x\n", &es).words), ["casa", "a, b"]);
        assert_eq!(texts(&read_words("casa\thouse\nperro\tdog\n", &es).words), ["casa", "perro"]);
        assert_eq!(texts(&read_words("casa;house\nperro;dog\n", &es).words), ["casa", "perro"]);
        assert_eq!(texts(&read_words("#separator:tab\ncasa\thouse\n#x\nperro\tdog\n", &es).words), ["casa", "perro"]);
    }
}
