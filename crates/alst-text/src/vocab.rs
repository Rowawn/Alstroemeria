//! How many words does someone know (SPEC §3.4)? A yes/no check of 40 words from a frequency list, a share of them
//! invented, and the estimate made of the answers. Pure and seeded: the same seed gives the same words.

use crate::wordlist::{FrequencyList, Listed};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// In each of the two rounds.
const REAL: usize = 14;
const INVENTED: usize = 6;
/// Letters of an invented word: too many of five letters or fewer turn out to be real.
const SHORTEST: usize = 6;
/// Fewer answers to real words say too little.
const ENOUGH: usize = 12;
/// Words on one page of the sweep.
pub const PAGE: usize = 50;
/// The largest share, by the estimate, of words taken as known unseen that the learner may not know.
const DOUBT: f64 = 0.1;

/// splitmix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn below(&mut self, n: usize) -> usize {
        ((self.next() * n as f64) as usize).min(n.saturating_sub(1))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Question {
    pub text: String,
    /// Place in the frequency list, 0 the most common; `None` for an invented word.
    pub rank: Option<usize>,
}

/// One of two rounds of 20 words, from common to rare, invented ones among them (fewer, or none, where the list's words give no
/// pattern to invent from). The first round goes over the whole list; the second, given the answers and words of the first, over
/// the part of it where they leave the learner's knowledge in doubt. `is_word`: whether a dictionary has it, since an invented
/// word must not exist. `fit`: whether a word of the list may be asked (no name, no curse word).
pub fn questions(list: &FrequencyList, seed: u64, first: &[Answer], shown: &[String], is_word: &dyn Fn(&str) -> bool, fit: &dyn Fn(&str) -> bool) -> Vec<Question> {
    let mut rng = Rng(if first.is_empty() { seed } else { !seed });
    let n = list.words.len();
    let (from, to) = if first.is_empty() {
        (20.0f64.min(n as f64 / 4.0).max(1.0), n as f64)
    } else {
        let belief = Belief::new(first, n);
        let falls_to = |chance: f64| {
            let r = (0..n).step_by((n / 1000).max(1)).find(|r| belief.chance(*r) < chance).unwrap_or(n);
            r.max(20) as f64
        };
        let to = falls_to(0.15).max(n as f64 / 50.0).min(n as f64);
        (falls_to(0.85).min(to / 6.0).max(1.0), to)
    };
    let mut out: Vec<Question> = vec![];
    // One word from each of 14 stretches, each a fixed factor longer than the one before.
    let step = (to / from).ln() / REAL as f64;
    for i in 0..REAL {
        let edge = |i: usize| ((from.ln() + step * i as f64).exp().round() as usize).min(n);
        let (a, b) = (edge(i), edge(i + 1).max(edge(i) + 1).min(n));
        // Very short words say little.
        let pick = (0..20).filter(|_| a < b).map(|_| a + rng.below(b - a)).find(|&r| {
            let text = &list.words[r].text;
            text.chars().count() > 2 && !shown.contains(text) && !out.iter().any(|q| q.rank == Some(r)) && fit(&list.words[r].key)
        });
        if let Some(r) = pick {
            out.push(Question { text: list.words[r].text.clone(), rank: Some(r) });
        }
    }
    out.sort_by_key(|q| q.rank);
    // Anywhere but at the very start.
    for text in invent(list, INVENTED, shown, &mut rng, is_word) {
        let at = 2 + rng.below(out.len().saturating_sub(1));
        out.insert(at.min(out.len()), Question { text, rank: None });
    }
    out
}

/// Words that look like the list's but are in neither the list nor a dictionary. Built letter by letter from which letter
/// follows which three (from a short list, two) in real words. Refused are those that begin like a real word, since they may be a form of it that the
/// list lacks (cantábamos); those one letter or accent away from one, which a learner may take for it (embiarme); and those whose
/// accents real words don't have so (sábieronos), which would give them away.
fn invent(list: &FrequencyList, count: usize, shown: &[String], rng: &mut Rng, is_word: &dyn Fn(&str) -> bool) -> Vec<String> {
    const END: char = '\0';
    let models: Vec<Vec<char>> = list
        .words
        .iter()
        .take(8000)
        .filter(|w| w.word_count == 1 && w.key.chars().all(char::is_alphabetic))
        .map(|w| w.key.chars().collect::<Vec<_>>())
        .filter(|c: &Vec<char>| c.len() <= 11)
        .collect();
    // Words of a script with an alphabet need some length to look like one; two characters are a word in Japanese or Korean,
    // and too few words share them: look at one.
    let long: Vec<&Vec<char>> = models.iter().filter(|c| c.len() >= SHORTEST).collect();
    let alphabet = long.len() * 4 > models.len();
    // Three letters back make words that can be said, but from few words mostly real ones (estarían).
    let back = if long.len() < 4000 { 2 } else { 3 };
    let (models, min, back) = if alphabet { (long, SHORTEST, back) } else { (models.iter().filter(|c| c.len() >= 2).collect(), 2, 1) };
    let mut follow: HashMap<&[char], Vec<char>> = HashMap::new();
    let mut accents: HashMap<Vec<char>, usize> = HashMap::new();
    for w in &models {
        for i in back..=w.len() {
            follow.entry(&w[i - back..i]).or_default().push(w.get(i).copied().unwrap_or(END));
        }
        *accents.entry(accent_pattern(w)).or_default() += 1;
    }
    if models.is_empty() {
        return vec![];
    }
    let mut keys: Vec<&str> = list.words.iter().map(|w| w.key.as_str()).collect();
    keys.sort_unstable();
    let known = |start: &str| keys.get(keys.partition_point(|k| *k < start)).is_some_and(|k| k.starts_with(start));
    let bare: Vec<Vec<char>> = if alphabet { list.words.iter().map(|w| w.key.chars().map(plain).collect()).collect() } else { vec![] };
    let mut out: Vec<String> = vec![];
    for _ in 0..count * 2000 {
        if out.len() == count {
            break;
        }
        let mut w: Vec<char> = models[rng.below(models.len())][..back].to_vec();
        let whole = loop {
            match follow.get(&w[w.len() - back..]).map(|f| f[rng.below(f.len())]) {
                None | Some(END) => break true,
                Some(_) if w.len() >= 10 => break false,
                Some(c) => w.push(c),
            }
        };
        if !whole || w.len() < min || (alphabet && accents.get(&accent_pattern(&w)).is_none_or(|n| *n * 1000 < models.len())) {
            continue;
        }
        let word: String = w.iter().collect();
        let stem: String = if alphabet { w[..(w.len() * 11).div_ceil(20).max(4)].iter().collect() } else { word.clone() };
        let alike = |o: &String| o.chars().take(4).eq(word.chars().take(4)) && alphabet;
        if known(&stem) || keys.binary_search(&word.as_str()).is_ok() || out.iter().chain(shown).any(|o| *o == word || alike(o)) || is_word(&word) {
            continue;
        }
        let letters: Vec<char> = w.iter().copied().map(plain).collect();
        if !bare.iter().any(|b| one_letter_apart(&letters, b)) {
            out.push(word);
        }
    }
    out
}

/// A letter without its accent, for the accents of Latin script.
fn plain(c: char) -> char {
    match c {
        'à'..='å' => 'a',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ò'..='ö' => 'o',
        'ù'..='ü' => 'u',
        _ => c,
    }
}

/// Where a word has its accents, counted from its end: what follows the first one, as vowels, consonants and the last letter.
/// Empty without accents.
fn accent_pattern(word: &[char]) -> Vec<char> {
    let Some(at) = word.iter().position(|c| plain(*c) != *c) else { return vec![] };
    let class = |c: char| match plain(c) {
        p if p != c => '\'',
        'a' | 'e' | 'i' | 'o' | 'u' => 'V',
        _ => 'C',
    };
    let mut pattern: Vec<char> = word[at..].iter().map(|c| class(*c)).collect();
    if pattern.last() == Some(&'C') {
        pattern.extend(word.last());
    }
    pattern
}

/// Whether two words are the same but for one letter: another one, one more or one less.
fn one_letter_apart(a: &[char], b: &[char]) -> bool {
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let left = a.len().min(b.len()) - start;
    let end = a.iter().rev().zip(b.iter().rev()).take(left).take_while(|(x, y)| x == y).count();
    a.len().max(b.len()) - start - end <= 1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// As in `Question`.
    pub rank: Option<usize>,
    pub yes: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Estimate {
    /// Words of the list the learner probably knows, and the range it is in with a chance of 80%. Rounded.
    pub known: usize,
    pub low: usize,
    pub high: usize,
    /// The learner may know more than the list has.
    pub whole_list: bool,
    /// Where the sweep starts: words before it are taken as known.
    pub start: usize,
    /// How many invented words were shown, and to how many the answer was yes.
    pub invented: usize,
    pub invented_yes: usize,
}

/// What the answers say about each rank: a weighted set of possible learners.
///
/// A learner knows the word at rank r with the chance 1 / (1 + (r / middle)^(1 / width)), says yes to a word they don't know with
/// the chance `guess` (the same for real and invented words, which is what the invented ones are for), and no to one they know
/// with a small fixed chance.
pub struct Belief {
    /// (weight, middle, 1 / width)
    learners: Vec<(f64, f64, f64)>,
    n: usize,
}

fn knows(rank: usize, middle: f64, steep: f64) -> f64 {
    1.0 / (1.0 + ((rank as f64 + 1.0) / middle).powf(steep))
}

impl Belief {
    pub fn new(answers: &[Answer], n: usize) -> Belief {
        const SLIP: f64 = 0.03;
        // (width, how usual it is): the wide ones turn a few guesses into thousands of words.
        const WIDTHS: [(f64, f64); 6] = [(0.3, 0.6), (0.45, 1.0), (0.6, 1.0), (0.8, 0.5), (1.0, 0.7), (1.3, 0.2)];
        const GUESS: [f64; 10] = [0.01, 0.03, 0.06, 0.1, 0.16, 0.24, 0.34, 0.46, 0.6, 0.75];
        let (a, b) = (3f64.ln(), (n.max(10) as f64 * 6.0).ln());
        let mut learners = vec![];
        for i in 0..60 {
            let middle = (a + (b - a) * i as f64 / 59.0).exp();
            for (width, usual) in WIDTHS {
                let mut weight = 0.0;
                for (g, guess) in GUESS.iter().enumerate() {
                    // The steps of `GUESS` widen, and most people guess little.
                    let prior = (1.0 - guess).powi(5) * (GUESS.get(g + 1).unwrap_or(&0.9) - guess);
                    weight += answers.iter().fold(prior, |p, a| {
                        let yes = match a.rank {
                            None => *guess,
                            Some(r) => {
                                let k = knows(r, middle, 1.0 / width);
                                k * (1.0 - SLIP) + (1.0 - k) * guess
                            }
                        };
                        p * if a.yes { yes } else { 1.0 - yes }
                    });
                }
                learners.push((weight * usual, middle, 1.0 / width));
            }
        }
        let total: f64 = learners.iter().map(|l| l.0).sum();
        learners.iter_mut().for_each(|l| l.0 /= total);
        Belief { learners, n }
    }

    /// The chance that the learner knows the word at a rank.
    pub fn chance(&self, rank: usize) -> f64 {
        self.learners.iter().map(|(w, m, s)| w * knows(rank, *m, *s)).sum()
    }

    /// Sum over ranks `0..end` of `f`, from about 200 of them.
    fn sum(end: usize, f: impl Fn(usize) -> f64) -> f64 {
        let (mut total, mut r) = (0.0, 0);
        while r < end {
            let step = (r / 30 + 1).min(end - r);
            total += f(r + step / 2) * step as f64;
            r += step;
        }
        total
    }

    /// About how many of the first `end` words the learner doesn't know.
    pub fn unknown_before(&self, end: usize) -> usize {
        Self::sum(end, |r| 1.0 - self.chance(r)).round() as usize
    }

    /// The longest run of pages from the most common word on of which the learner doesn't know more than a share.
    fn safe_end(&self, share: f64) -> usize {
        let mut unknown = 0.0;
        let pages = (1..=self.n / PAGE).filter(|p| {
            unknown += (1.0 - self.chance(p * PAGE - PAGE / 2)) * PAGE as f64;
            unknown <= share * (p * PAGE) as f64
        });
        pages.last().unwrap_or(0) * PAGE
    }

    /// Learners from the smallest vocabulary to the largest, with their weights.
    fn sizes(&self) -> Vec<(f64, f64)> {
        let mut v: Vec<(f64, f64)> = self.learners.iter().filter(|l| l.0 > 1e-5).map(|(w, m, s)| (Self::sum(self.n, |r| knows(r, *m, *s)), *w)).collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v
    }
}

/// Two leading digits: more would claim a precision that 40 answers can't give.
fn rounded(n: f64) -> usize {
    let unit = 10f64.powi((n.max(1.0).log10().floor() as i32 - 1).max(0));
    ((n / unit).round() * unit) as usize
}

/// The estimate for a list of `n` words. `None` with too few answers.
pub fn estimate(answers: &[Answer], n: usize) -> Option<Estimate> {
    if answers.iter().filter(|a| a.rank.is_some()).count() < ENOUGH || n == 0 {
        return None;
    }
    let belief = Belief::new(answers, n);
    let sizes = belief.sizes();
    let total: f64 = sizes.iter().map(|s| s.1).sum();
    let at = |share: f64| {
        let mut sum = 0.0;
        sizes.iter().find(|s| {
            sum += s.1;
            sum >= share * total
        }).or(sizes.last()).map_or(0.0, |s| s.0)
    };
    let known = at(0.5);
    // The rarest word still likely known, but near the estimate: neither thousands of words to tap through nor a leap past them.
    let likely = (0..n).step_by((n / 500).max(1)).take_while(|r| belief.chance(*r) >= 0.85).last().unwrap_or(0) as f64;
    let start = (likely.clamp(0.4 * known, 0.8 * known) as usize).min(belief.safe_end(DOUBT)) / PAGE * PAGE;
    let invented: Vec<&Answer> = answers.iter().filter(|a| a.rank.is_none()).collect();
    Some(Estimate {
        known: rounded(known).min(n),
        low: rounded(at(0.1)).min(n),
        high: rounded(at(0.9)).min(n),
        whole_list: at(0.9) > 0.93 * n as f64,
        start,
        invented: invented.len(),
        invented_yes: invented.iter().filter(|a| a.yes).count(),
    })
}

/// The `PAGE` New words from rank `from` on, with the ranks they span. The last page is shorter.
pub fn page_from<'a>(list: &'a FrequencyList, marked: &HashSet<String>, from: usize) -> (Range<usize>, Vec<&'a Listed>) {
    let mut words = vec![];
    let mut end = from.min(list.words.len());
    for w in &list.words[end..] {
        if words.len() == PAGE {
            break;
        }
        end += 1;
        if !marked.contains(&w.key) {
            words.push(w);
        }
    }
    (from.min(list.words.len())..end, words)
}

/// The `PAGE` New words just before rank `to`, most common first.
pub fn page_before<'a>(list: &'a FrequencyList, marked: &HashSet<String>, to: usize) -> (Range<usize>, Vec<&'a Listed>) {
    let to = to.min(list.words.len());
    let mut words = vec![];
    let mut start = to;
    while start > 0 && words.len() < PAGE {
        start -= 1;
        if !marked.contains(&list.words[start].key) {
            words.push(&list.words[start]);
        }
    }
    words.reverse();
    (start..to, words)
}

/// What the learner settled in the quick check and the sweep: every New word before rank `end` is known, except those they said
/// they don't know.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sweep {
    #[serde(default)]
    pub answers: Vec<Answer>,
    /// The ranks of the pages they went through.
    pub start: usize,
    pub end: usize,
    /// Keys of the words they tapped.
    #[serde(default)]
    pub unknown: HashSet<String>,
}

pub struct Settled<'a> {
    pub words: Vec<&'a Listed>,
    /// How many of `words` were never shown, about how many of those the learner may not know, and the rarest of them.
    pub assumed: usize,
    pub doubtful: usize,
    pub rarest_assumed: Vec<&'a str>,
    /// Words that have a status already.
    pub already: usize,
    pub refused: usize,
}

impl Sweep {
    pub fn settle<'a>(&self, list: &'a FrequencyList, marked: &HashSet<String>) -> Settled<'a> {
        let answered: HashMap<usize, bool> = self.answers.iter().filter_map(|a| Some((a.rank?, a.yes))).collect();
        let mut s = Settled { words: vec![], assumed: 0, doubtful: 0, rarest_assumed: vec![], already: 0, refused: 0 };
        for (rank, w) in list.words.iter().enumerate().take(self.end) {
            if marked.contains(&w.key) {
                s.already += 1;
            } else if self.unknown.contains(&w.key) || (answered.get(&rank) == Some(&false) && rank < self.start) {
                s.refused += 1;
            } else {
                s.words.push(w);
                if rank < self.start && !answered.contains_key(&rank) {
                    s.assumed += 1;
                    s.rarest_assumed.push(&w.text);
                }
            }
        }
        s.rarest_assumed.reverse();
        s.rarest_assumed.truncate(8);
        // Words already marked are the ones that are known best, so the doubt is about the others.
        s.doubtful = Belief::new(&self.answers, list.words.len()).unknown_before(self.start.min(self.end)).min(s.assumed);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wordlist::tests::{frequency, many_forms};

    fn list_of(n: usize) -> FrequencyList {
        let words = (0..n).map(|i| Listed { text: format!("palabra{i}"), key: format!("palabra{i}"), word_count: 1 }).collect();
        FrequencyList { words, ..Default::default() }
    }

    #[test]
    fn questions_go_from_common_to_rare_with_invented_words_between() {
        let list = frequency();
        let q = questions(&list, 7, &[], &[], &|_| false, &|_| true);
        assert_eq!(q, questions(&list, 7, &[], &[], &|_| false, &|_| true), "the same seed, the same words");
        assert_ne!(q, questions(&list, 8, &[], &[], &|_| false, &|_| true));
        let ranks: Vec<usize> = q.iter().filter_map(|q| q.rank).collect();
        assert_eq!((ranks.len(), q.len()), (REAL, REAL + INVENTED));
        assert!(ranks.is_sorted() && ranks[0] < 60 && *ranks.last().unwrap() > list.words.len() / 2, "{ranks:?}");
        assert!(q[..2].iter().all(|q| q.rank.is_some()));
        assert!(q.iter().all(|q| q.rank.is_none_or(|r| list.words[r].text == q.text)));
    }

    #[test]
    fn the_second_round_looks_where_the_first_left_doubt() {
        let list = frequency();
        let first = questions(&list, 3, &[], &[], &|_| false, &|_| true);
        let shown: Vec<String> = first.iter().map(|q| q.text.clone()).collect();
        let answers: Vec<Answer> = first.iter().map(|q| Answer { rank: q.rank, yes: q.rank.is_some_and(|r| r < 400) }).collect();
        let second = questions(&list, 3, &answers, &shown, &|_| false, &|_| true);
        assert!(second.len() > 15 && second.iter().all(|q| !shown.contains(&q.text)));
        let ranks: Vec<usize> = second.iter().filter_map(|q| q.rank).collect();
        assert!(ranks.is_sorted());
        assert!(ranks.iter().filter(|r| (100..2000).contains(*r)).count() * 2 > ranks.len(), "{ranks:?}");
    }

    #[test]
    fn invented_words_are_not_words() {
        let all = many_forms();
        // The list lacks some forms of every word.
        let mut list = frequency();
        let mut i = 0;
        list.words.retain(|_| {
            i += 1;
            i * 31 % 7 < 4
        });
        let mut shown = vec![];
        for seed in 0..40 {
            for q in questions(&list, seed, &[], &[], &|w| w.starts_with('b'), &|_| true).iter().filter(|q| q.rank.is_none()) {
                assert!(!all.contains(&q.text), "{} is real", q.text);
                assert!(!q.text.starts_with('b'), "{} is in the dictionary", q.text);
                assert!((SHORTEST..=10).contains(&q.text.chars().count()) && q.text.chars().all(char::is_alphabetic));
                shown.push(q.text.clone());
            }
        }
        assert!(shown.len() > 150, "only {}", shown.len());
        println!("{:?}", &shown[..24]);
    }

    #[test]
    fn invented_words_have_accents_like_real_ones_and_are_no_misspellings() {
        let list = frequency();
        let words: Vec<Vec<char>> = list.words.iter().map(|w| w.key.chars().map(plain).collect()).collect();
        let mut found = 0;
        for seed in 0..60 {
            for q in questions(&list, seed, &[], &[], &|_| false, &|_| true).iter().filter(|q| q.rank.is_none()) {
                let letters: Vec<char> = q.text.chars().collect();
                assert!(letters.iter().filter(|c| plain(**c) != **c).count() <= 1, "{}: two accents", q.text);
                let letters: Vec<char> = letters.into_iter().map(plain).collect();
                assert!(!words.iter().any(|w| one_letter_apart(w, &letters)), "{} is nearly a word", q.text);
                found += 1;
            }
        }
        assert!(found > 200, "only {found}");
        let pattern = |w: &str| accent_pattern(&w.chars().collect::<Vec<_>>()).into_iter().collect::<String>();
        assert_eq!(["casa", "árbol", "hablará", "únicos"].map(pattern), ["", "'CCVCl", "'", "'CVCVCs"]);
        let apart = |a: &str, b: &str| one_letter_apart(&a.chars().collect::<Vec<_>>(), &b.chars().collect::<Vec<_>>());
        assert!(apart("embiarme", "enbiarme") && apart("llamo", "llamos") && apart("casa", "casa") && apart("gato", "rato"));
        assert!(!apart("llamo", "llamado") && !apart("cola", "loca") && !apart("explatado", "exaltado"));
    }

    #[test]
    fn unfit_words_are_not_asked() {
        let list = frequency();
        for seed in 0..20 {
            let q = questions(&list, seed, &[], &[], &|_| false, &|w| !w.contains('b'));
            let ranks = q.iter().filter(|q| q.rank.is_some());
            assert!(ranks.clone().count() >= REAL - 1 && ranks.clone().all(|q| !q.text.contains('b')), "{q:?}");
        }
    }

    #[test]
    fn few_of_the_words_taken_as_known_are_in_doubt() {
        // Someone whose knowledge thins out slowly: half of the words around rank 1000, a few of the rare ones.
        for (middle, seed) in [(300.0, 1), (1000.0, 2), (1000.0, 3), (5000.0, 4)] {
            let mut rng = Rng(seed);
            let answers: Vec<Answer> = (0..40).map(|i| (20.0 * 1.2f64.powi(i)) as usize).map(|r| Answer { rank: Some(r), yes: rng.next() < knows(r, middle, 1.0) }).chain((0..12).map(|_| Answer { rank: None, yes: false })).collect();
            let e = estimate(&answers, 40_000).unwrap();
            let doubtful = Belief::new(&answers, 40_000).unknown_before(e.start);
            assert!(doubtful as f64 <= DOUBT * e.start as f64 + 5.0, "{middle}: {doubtful} of {}", e.start);
        }
    }

    #[test]
    fn words_of_two_characters_can_be_invented_too() {
        let chars: Vec<char> = "山川水火木金土日月年人本学生先新古高安大小中上下左右前後".chars().collect();
        let mut list = FrequencyList::default();
        for (i, a) in chars.iter().enumerate() {
            for b in chars.iter().skip(i % 3).step_by(3) {
                let w = format!("{a}{b}");
                list.words.push(Listed { text: w.clone(), key: w, word_count: 1 });
            }
        }
        let q = questions(&list, 1, &[], &[], &|_| false, &|_| true);
        let made: Vec<&Question> = q.iter().filter(|q| q.rank.is_none()).collect();
        assert!(!made.is_empty());
        assert!(made.iter().all(|m| list.words.iter().all(|w| w.key != m.text)));
    }

    /// A simulated learner: knows words by a curve, says yes to a share `guess` of those they don't know.
    fn simulate(n: usize, middle: f64, width: f64, guess: f64, seed: u64) -> (usize, Estimate) {
        let mut rng = Rng(seed ^ 0xabcdef);
        let list = list_of(n);
        let known: Vec<bool> = (0..n).map(|r| rng.next() < knows(r, middle, 1.0 / width)).collect();
        let mut answers: Vec<Answer> = vec![];
        for _ in 0..2 {
            let mut q: Vec<Option<usize>> = questions(&list, seed, &answers, &[], &|_| false, &|_| true).into_iter().filter_map(|q| q.rank).map(Some).collect();
            q.extend([None; INVENTED]);
            answers.extend(q.into_iter().map(|rank| Answer {
                rank,
                yes: rank.is_some_and(|r| known[r] && rng.next() > 0.03) || rng.next() < guess,
            }));
        }
        (known.iter().filter(|k| **k).count(), estimate(&answers, n).unwrap())
    }

    #[test]
    fn the_estimate_is_near_the_truth_for_simulated_learners() {
        const RUNS: u64 = 30;
        println!("learner                  truth   median est.   typical error   in 80% range   sweep starts at");
        for (name, middle, width, guess) in [
            ("beginner", 300.0, 0.5, 0.05),
            ("beginner, guesses", 300.0, 0.5, 0.3),
            ("intermediate", 4000.0, 0.6, 0.05),
            ("intermediate, guesses", 4000.0, 0.6, 0.3),
            ("intermediate, wide", 4000.0, 1.0, 0.1),
            ("advanced", 15000.0, 0.5, 0.05),
            ("advanced, guesses", 15000.0, 0.5, 0.3),
        ] {
            let mut errors = vec![];
            let (mut truths, mut found, mut starts, mut inside) = (0, vec![], vec![], 0);
            for seed in 0..RUNS {
                let (truth, e) = simulate(40_000, middle, width, guess, seed);
                errors.push((e.known as f64 / truth as f64).ln().abs());
                inside += usize::from((e.low..=e.high).contains(&truth));
                truths += truth;
                found.push(e.known);
                starts.push(e.start);
                assert!(e.start as f64 <= 0.85 * e.known as f64 + 50.0);
            }
            errors.sort_by(f64::total_cmp);
            found.sort();
            starts.sort();
            let mid = RUNS as usize / 2;
            let (error, bias) = (errors[mid].exp() - 1.0, found[mid] as f64 / (truths as f64 / RUNS as f64));
            println!("{name:22} {:7} {:10} {:14.0}% {:13}% {:12}", truths / RUNS as usize, found[mid], error * 100.0, inside * 100 / RUNS as usize, starts[mid]);
            assert!(error < 0.6, "{name}: typical error {error}");
            assert!((0.7..1.55).contains(&bias), "{name}: leans by {bias}");
            assert!(inside * 100 / RUNS as usize >= 65, "{name}: range too narrow");
        }
    }

    #[test]
    fn guessing_lowers_the_estimate_and_extremes_stay_in_bounds() {
        let ranks = |yes: &dyn Fn(usize) -> bool, guessed: usize| -> Vec<Answer> {
            let mut v: Vec<Answer> = (0..2 * REAL).map(|i| 20 << (i / 3)).map(|r| Answer { rank: Some(r), yes: yes(r) }).collect();
            v.extend((0..2 * INVENTED).map(|i| Answer { rank: None, yes: i < guessed }));
            v
        };
        let n = 20_000;
        let honest = estimate(&ranks(&|r| r < 3000, 0), n).unwrap();
        let guesses = estimate(&ranks(&|r| r < 3000 || r % 3 == 0, 5), n).unwrap();
        let taken_at_its_word = estimate(&ranks(&|r| r < 3000 || r % 3 == 0, 0), n).unwrap();
        assert!((2500..6000).contains(&honest.known), "{honest:?}");
        assert!(guesses.known <= taken_at_its_word.known, "{guesses:?} {taken_at_its_word:?}");
        assert_eq!((guesses.invented, guesses.invented_yes), (12, 5));
        let all = estimate(&ranks(&|_| true, 0), n).unwrap();
        assert!(all.whole_list && all.known <= n && all.high <= n && all.low > 5000, "{all:?}");
        let none = estimate(&ranks(&|_| false, 0), n).unwrap();
        assert!(none.known < 60 && none.start < 50, "{none:?}");
        // Yes to everything, invented words too, says nothing about the words.
        let blind = estimate(&ranks(&|_| true, 12), n).unwrap();
        assert!(blind.low < all.low / 2, "{blind:?}");
        assert_eq!(estimate(&ranks(&|_| true, 0)[..8], n), None);
    }

    #[test]
    fn a_sweep_settles_words_before_its_end_and_no_others() {
        let list = list_of(1000);
        let marked: HashSet<String> = [3, 210].map(|i| format!("palabra{i}")).into();
        let answers = vec![Answer { rank: Some(10), yes: true }, Answer { rank: Some(20), yes: false }, Answer { rank: Some(230), yes: false }, Answer { rank: Some(700), yes: true }];
        let sweep = Sweep { answers, start: 200, end: 250, unknown: ["palabra205".to_string()].into() };
        let s = sweep.settle(&list, &marked);
        assert_eq!((s.already, s.refused), (2, 2));
        assert_eq!(s.words.len(), 250 - 4);
        assert_eq!(s.assumed, 200 - 3, "one is marked, two were asked");
        assert_eq!(s.rarest_assumed[0], "palabra199");
        assert!(s.words.iter().any(|w| w.text == "palabra230"), "left as known on a page, whatever the check said");
        assert!(!s.words.iter().any(|w| w.text == "palabra700"));
        assert!(s.doubtful > 0 && s.doubtful <= s.assumed);
    }

    #[test]
    fn pages_hold_only_new_words_and_know_their_span() {
        let list = list_of(200);
        let marked: HashSet<String> = (60..70).map(|i| format!("palabra{i}")).collect();
        let (span, words) = page_from(&list, &marked, 50);
        assert_eq!((span, words.len(), words[10].text.as_str()), (50..110, 50, "palabra70"));
        let (span, words) = page_before(&list, &marked, 100);
        assert_eq!((span, words.len(), words[0].text.as_str()), (40..100, 50, "palabra40"));
        assert_eq!(page_from(&list, &marked, 190).1.len(), 10);
        assert_eq!(page_before(&list, &marked, 20).0, 0..20);
        assert!(page_from(&list, &marked, 900).1.is_empty());
    }
}
