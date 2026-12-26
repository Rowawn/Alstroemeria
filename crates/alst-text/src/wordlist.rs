//! Word lists from files or pasted text (SPEC §3.4): frequency lists, cleaned for the quick check and the sweep, and lists of
//! words to mark as known.

use crate::LanguageDef;
use crate::table::{Order, is_number, order, records};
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

/// A line of a frequency list: its word, and the value that says how common that is.
type Ranked = (String, Option<f64>);

/// Split a frequency list into its lines, most common first, and whether it has counts.
fn ranked(text: &str) -> crate::Result<(Vec<Ranked>, bool)> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    let most = |f: &dyn Fn(&str) -> bool| lines.iter().filter(|l| f(l)).count() * 2 > lines.len();
    // A comma between digits belongs to the number: `casa 1,234`.
    let by_word = |c: Option<char>| c.is_some_and(|c| c == '"' || c.is_alphabetic());
    let divides = |l: &str| l.match_indices(',').any(|(i, _)| by_word(l[..i].trim_end().chars().next_back()) || by_word(l[i + 1..].trim_start().chars().next()));
    let delimiter = if most(&|l| l.contains('\t')) {
        Some('\t')
    } else if most(&|l| l.contains(';')) {
        Some(';')
    } else {
        most(&divides).then_some(',')
    };
    let mut rows: Vec<Vec<String>> = match delimiter {
        Some(d) => records(text, d).into_iter().map(|r| r.iter().map(|c| c.trim().to_string()).collect()).collect(),
        None => lines.iter().map(|l| l.split_whitespace().map(|c| c.trim_matches(['"', ',', ';']).to_string()).filter(|c| !c.is_empty()).collect()).collect(),
    };
    let mut widths: HashMap<usize, usize> = HashMap::new();
    for r in &rows {
        *widths.entry(r.len()).or_default() += 1;
    }
    let width = widths.into_iter().max_by_key(|w| (w.1, w.0)).map_or(0, |w| w.0);

    let known = |r: &[String]| WORD_HEADINGS.iter().find_map(|h| r.iter().position(|c| c.to_lowercase() == *h));
    let numbered = |r: &[String]| r.iter().any(|c| is_number(c));
    let headed = rows.first().is_some_and(|r| !numbered(r) && (known(r).is_some() || (rows.len() > 1 && rows.iter().filter(|r| numbered(r)).count() * 2 > rows.len())));
    let heading = if headed { rows.remove(0) } else { vec![] };
    let mostly_words = |i: usize| rows.iter().filter(|r| r.len() == width && !is_number(&r[i])).count() * 2 > rows.iter().filter(|r| r.len() == width).count();
    let at = known(&heading).filter(|i| *i < width).or_else(|| (0..width).find(|i| mostly_words(*i))).unwrap_or(0);

    // In a line with more or fewer cells than the others, the word is the first that is no number.
    let word_at = |r: &[String]| if r.len() == width { Some(at) } else { r.iter().position(|c| !is_number(c)) };
    let cell = |r: &[String], i: usize| -> Option<usize> {
        // Between spaces, it is the word that has a part too many.
        let i = if delimiter.is_none() && i > at { (i + r.len()).checked_sub(width)? } else { i };
        (i < r.len() && word_at(r) != Some(i)).then_some(i)
    };
    let columns: Vec<_> = (0..width)
        .filter(|i| *i != at)
        .map(|i| (rows.iter().map(|r| cell(r, i).map(|i| r[i].as_str())).collect(), heading.get(i).map(String::as_str)))
        .collect();
    let order = order(&columns).ok_or_else(|| {
        crate::Error::Import(
            "the app can't tell which words of this list are the most common, because its numbers can be read in more than one way: use a list with one word per line and how often it occurs, or give the column of counts the heading \"count\"".into(),
        )
    })?;
    let words = rows.iter().map(|r| word_at(r).map(|i| r[i].clone()).unwrap_or_default());
    let with = |values: Vec<Option<f64>>| words.clone().zip(values).filter(|r| r.1.is_some()).collect::<Vec<Ranked>>();
    Ok(match order {
        Order::Lines => (words.map(|w| (w, None)).collect(), false),
        Order::Highest(values) => {
            let mut raw = with(values);
            raw.sort_by(|a, b| b.1.unwrap_or(0.0).total_cmp(&a.1.unwrap_or(0.0)));
            (raw, true)
        }
        Order::Lowest(values) => {
            let mut raw = with(values);
            raw.sort_by(|a, b| a.1.unwrap_or(0.0).total_cmp(&b.1.unwrap_or(0.0)));
            (raw, false)
        }
    })
}

/// A frequency list, cleaned: `word count` lines, or a table with a word and a count, share or rank in each line, in any order; without
/// numbers, the most common word is first. Fails if the numbers can mean several things, or if hardly anything is left, as when the
/// file is something else.
pub fn read_frequency(text: &str, lang: &LanguageDef) -> crate::Result<FrequencyList> {
    let (raw, counted) = ranked(text.trim_start_matches('\u{feff}'))?;

    let capital = |w: &str| w.chars().next().is_some_and(char::is_uppercase);
    // Names can be told by their capital only where ordinary words have none: in a list with both, that isn't of a language
    // that writes all nouns so.
    let capitals = raw.iter().take(5000).filter(|r| capital(&r.0)).count();
    let cased = capitals > 0 && capitals * 5 < raw.len().min(5000);
    let lower: HashSet<&str> = if cased { raw.iter().map(|r| r.0.as_str()).filter(|w| !capital(w)).collect() } else { HashSet::new() };

    let mut list = FrequencyList::default();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut counts: Vec<f64> = vec![];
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
        if let Some(at) = seen.get(&w.key) {
            counts[*at] += count.unwrap_or(0.0);
            list.dropped.repeated += 1;
            continue;
        }
        seen.insert(w.key.clone(), list.words.len());
        counts.push(count.unwrap_or(0.0));
        // As in the middle of a sentence; the names are gone already.
        let text = if cased && capital(&w.text) { w.text.to_lowercase() } else { w.text };
        list.words.push(Listed { text, ..w });
    }
    if counted {
        let mut order: Vec<usize> = (0..counts.len()).collect();
        order.sort_by(|&a, &b| counts[b].total_cmp(&counts[a]));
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

/// Words to mark, from pasted text or a file: one per line, or a table (tabs, commas, semicolons) with a column of words, by its
/// heading or else the first. A single line of words separated by commas works too.
pub fn read_words(text: &str, lang: &LanguageDef) -> WordList {
    let text = text.trim_start_matches('\u{feff}');
    let heading = |f: &str| WORD_HEADINGS.contains(&f.trim().to_lowercase().as_str());
    let table = ['\t', ';', ','].into_iter().map(|d| records(text, d)).find(|rows| {
        rows.first().is_some_and(|r| r.len() > 1 && r.iter().any(|f| heading(f))) || (!rows.is_empty() && rows.iter().filter(|r| r.len() > 1).count() * 5 >= rows.len() * 4)
    });
    let is_table = table.is_some();
    let mut entries: Vec<String> = match table {
        Some(rows) if rows.len() == 1 => rows.into_iter().flatten().collect(),
        Some(rows) => {
            let named = rows[0].iter().position(|f| heading(f));
            // A first column of numbers counts the rows.
            let numbers = |i: usize| rows.iter().filter(|r| r.get(i).is_some_and(|c| is_number(c))).count() * 2 > rows.len();
            let column = named.or_else(|| (0..rows[0].len()).find(|i| !numbers(*i))).unwrap_or(0);
            rows.into_iter().skip(usize::from(named.is_some())).map(|r| r.into_iter().nth(column).unwrap_or_default()).collect()
        }
        None => text.split(['\n', '\r']).filter(|l| !l.trim().is_empty() && !l.starts_with('#')).map(|l| l.trim().trim_matches('"').to_string()).collect(),
    };
    if !is_table && entries.len() > 1 && heading(&entries[0]) {
        entries.remove(0);
    }

    let mut list = WordList::default();
    let mut seen = HashSet::new();
    for e in &entries {
        // A frequency list works here too: leave its numbers out.
        let words: Vec<&str> = e.split_whitespace().filter(|w| !is_number(w)).collect();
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
    fn the_column_that_says_how_common_a_word_is() {
        let es = spanish();
        let forms = many_forms();
        let n = forms.len();
        let zipf = |i: usize| 5_000_000 / (i + 1);
        // `keep` lists the ranks in the order they have in the file.
        let file = |keep: &[usize], f: &dyn Fn(usize, usize, &str) -> String| keep.iter().enumerate().map(|(line, &i)| f(line, i, &forms[i])).collect::<Vec<_>>().join("\n");
        let sorted: Vec<usize> = (0..n).collect();
        let mut alphabet = sorted.clone();
        alphabet.sort_by_key(|i| &forms[*i]);
        let grouped = |mut v: usize, sep: &str| {
            let mut out = String::new();
            while v >= 1000 {
                out = format!("{sep}{:03}{out}", v % 1000);
                v /= 1000;
            }
            format!("{v}{out}")
        };
        let sum = |i: usize| 100.0 - 95.0 / (i as f64 + 1.0).sqrt();
        let cases: [(&str, String); 24] = [
            ("rank with a dot", file(&sorted, &|_, i, w| format!("{}. {w}", i + 1))),
            ("rank after the word", file(&sorted, &|_, i, w| format!("{w} {}", i + 1))),
            ("rank from 0", file(&sorted, &|_, i, w| format!("{i},{w}"))),
            ("only a rank, by the alphabet", file(&alphabet, &|_, i, w| format!("{w}\t{}", i + 1))),
            ("rank, count, running share", file(&sorted, &|_, i, w| format!("{},{w},{},{:.2}%", i + 1, zipf(i), sum(i)))),
            ("the same, headings, no sign", format!("rank,word,count,cum%\n{}", file(&sorted, &|_, i, w| format!("{},{w},{},{:.2}", i + 1, zipf(i), sum(i))))),
            ("rank and running share", file(&sorted, &|_, i, w| format!("{};{w};{:.4}", i + 1, sum(i)))),
            ("rank, part of speech, count", format!("rank\tlemma\tPoS\tfreq\n{}", file(&sorted, &|_, i, w| format!("{}\t{w}\tv\t{}", i + 1, zipf(i))))),
            ("share", file(&sorted, &|_, i, w| format!("{w} {:.6}%", 100.0 / (i + 2) as f64))),
            ("per million, decimal point", file(&alphabet, &|_, i, w| format!("{w} {:.3}", 60_000.0 / (i + 1) as f64))),
            ("per million, decimal comma", file(&alphabet, &|_, i, w| format!("{w};{:.3}", 60_000.0 / (i + 1) as f64).replace('.', ","))),
            ("per million, scientific", file(&alphabet, &|_, i, w| format!("{w}\t{:e}", 0.05 / (i + 1) as f64))),
            ("thousands with commas", file(&alphabet, &|_, i, w| format!("{w} {}", grouped(zipf(i), ",")))),
            ("thousands with dots", file(&alphabet, &|_, i, w| format!("{w}\t{}", grouped(zipf(i), ".")))),
            ("thousands and decimals", file(&alphabet, &|_, i, w| format!("{w};{},{:02}", grouped(zipf(i), "."), i % 90))),
            ("thousands in quotes", file(&alphabet, &|_, i, w| format!("\"{w}\",\"{}\"", grouped(zipf(i), ",")))),
            ("count, by the alphabet", file(&alphabet, &|_, i, w| format!("{w} {}", zipf(i)))),
            ("count before the word", file(&alphabet, &|_, i, w| format!("{:>9} {w}", zipf(i)))),
            ("numbered lines, by the alphabet", file(&alphabet, &|line, i, w| format!("{},{w},{}", line + 1, zipf(i)))),
            ("rank and count, by the alphabet", file(&alphabet, &|_, i, w| format!("{},{w},{}", i + 1, zipf(i)))),
            ("two counts, by the alphabet", file(&alphabet, &|_, i, w| format!("{w}\t{}\t{:.2}", zipf(i), zipf(i) as f64 / 90.0))),
            ("a named count among others", format!("word,length,count\n{}", file(&alphabet, &|_, i, w| format!("{w},{},{}", w.len(), zipf(i))))),
            ("a named rank among others", format!("Rank,Word,Length\n{}", file(&sorted, &|_, i, w| format!("{},{w},{}", i + 1, w.len())))),
            ("words only, with a heading", format!("word\n{}", file(&sorted, &|_, _, w| w.to_string()))),
        ];
        let mut right = vec![];
        for (what, text) in &cases {
            let list = read_frequency(text, &es).unwrap_or_else(|e| panic!("{what}: {e}"));
            right.push((*what, list.words.len(), texts(&list.words)[..200] == forms.iter().map(String::as_str).collect::<Vec<_>>()[..200]));
        }
        assert_eq!(right, cases.iter().map(|c| (c.0, n, true)).collect::<Vec<_>>());

        // From the rarest word on, many share a count.
        let rarest: String = (0..n).rev().map(|i| format!("{} {}\n", forms[i], 1 + 2000 / (i + 1))).collect();
        assert_eq!(texts(&read_frequency(&rarest, &es).unwrap().words)[..3], [&forms[0], &forms[1], &forms[2]]);

        // What can't be told isn't guessed.
        for (what, text) in [
            ("a rank and a length", file(&sorted, &|_, i, w| format!("{},{w},{}", i + 1, w.len()))),
            ("two that contradict each other", file(&alphabet, &|_, i, w| format!("{w} {} {}", zipf(i), zipf(n - i)))),
            ("numbers that grow", file(&sorted, &|_, i, w| format!("{w} {}", 1000 + 37 * i))),
        ] {
            let error = read_frequency(&text, &es).map(|l| l.words[0].text.clone()).expect_err(what).to_string();
            assert!(error.contains("more than one way"), "{what}: {error}");
        }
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
        assert_eq!(texts(&read_words("1,casa\n2,perro\n", &es).words), ["casa", "perro"]);
    }

    #[test]
    fn notes_over_several_lines_are_no_words() {
        let es = spanish();
        let list = read_words("word,note\ncasa,\"where one lives\nmesa\n\nsilla, árbol\"\nperro,dog\n", &es);
        assert_eq!((texts(&list.words), list.skipped), (vec!["casa", "perro"], 0));
        let list = read_words("casa\t\"a \"\"big\"\" one\r\n# mesa\r\nsilla\"\r\nperro\tdog\r\n", &es);
        assert_eq!(texts(&list.words), ["casa", "perro"], "no heading, and most lines are inside the quotes");
        // A quote that is never closed takes nothing with it.
        assert_eq!(texts(&read_words("casa,\"house\nperro,dog\ngato,cat\n", &es).words), ["casa", "perro", "gato"]);
        assert_eq!(texts(&read_words("\"casa\nperro\"\ngato\n", &es).words), ["casa", "perro", "gato"]);
    }
}
