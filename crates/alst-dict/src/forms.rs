//! Form descriptions (SPEC §7): "third-person plural preterite of hablar", in the app's own words.
//!
//! Dictionaries label forms with grammatical tags. A table turns a set of tags into words. Nothing here knows a language:
//! `forms-default.json` covers common grammar in English, and a language extension can ship its own table
//! (`declarative.formDescriptions`) with corrections, pronouns and a wording in the language itself.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

type Tags = BTreeSet<String>;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FormTable {
    /// Applied in order: labels that have all of `tags` get `with` in their place. Merges synonyms, drops noise and
    /// corrects labels that can't be right in this language.
    #[serde(default)]
    replace: Vec<Replace>,
    /// Tags that can hold at once, such as first and third person: labels that differ only in these become one.
    #[serde(default)]
    together: Vec<Tags>,
    /// Pronouns attached to the form, by the tags that describe them. The first match counts.
    #[serde(default)]
    attached: Vec<Attached>,
    /// By language code; `en` is always there.
    wording: BTreeMap<String, Wording>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Replace {
    tags: Tags,
    with: Tags,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Attached {
    tags: Tags,
    /// Alternatives; the ones the form really ends in are used.
    text: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Wording {
    name: String,
    /// `{form}` and `{term}`.
    of: String,
    /// Between several readings of one form.
    or: String,
    /// Added when pronouns are attached: `{list}`.
    attached: String,
    and: String,
    /// The noun when a label only says things like "rare", or nothing known.
    form: String,
    /// In the order they are said. Each takes its tags, so list the longer combinations first.
    phrases: Vec<Phrase>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Phrase {
    tags: Tags,
    text: String,
    /// Needs a noun after it.
    #[serde(default)]
    qualifier: bool,
}

/// One label, taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Reading {
    tags: Tags,
    /// Pronouns the label names itself ("combined with direct object lo").
    pronouns: Vec<String>,
}

impl FormTable {
    pub fn from_json(json: &str) -> Result<Self, String> {
        let t: Self = serde_json::from_str(json).map_err(|e| format!("form descriptions: {e}"))?;
        if !t.wording.contains_key("en") {
            return Err("form descriptions: no English wording".into());
        }
        Ok(t)
    }

    /// The wordings to choose from: `(language code, name)`, English first.
    pub fn wordings(&self) -> Vec<(String, String)> {
        let mut all: Vec<_> = self.wording.iter().map(|(k, w)| (k.clone(), w.name.clone())).collect();
        all.sort_by_key(|(k, _)| k != "en");
        all
    }

    /// Describe `form` as a form of `term`. An unknown `wording` falls back to English.
    pub fn describe(&self, wording: &str, form: &str, term: &str, labels: &[String]) -> String {
        self.say(wording, form, Some(term), labels)
    }

    /// The same without naming the term, for where it stands beside the description. Empty when the labels say nothing.
    pub fn describe_briefly(&self, wording: &str, form: &str, labels: &[String]) -> String {
        self.say(wording, form, None, labels)
    }

    fn say(&self, wording: &str, form: &str, term: Option<&str>, labels: &[String]) -> String {
        let Some(w) = self.wording.get(wording).or_else(|| self.wording.get("en")) else { return String::new() };
        let mut readings: Vec<Reading> = Vec::new();
        for r in labels.iter().flat_map(|l| self.readings(l)) {
            self.add(&mut readings, r);
        }
        let mut said: Vec<(String, String)> = Vec::new(); // form, pronouns
        for r in &readings {
            let s = (w.say(&r.tags), self.pronouns(w, form, r));
            // A label with nothing to say adds nothing to one that has.
            if !said.contains(&s) && (s.0 != w.form || readings.len() == 1) {
                said.push(s);
            }
        }
        if term.is_none() && said.iter().all(|s| s.0 == w.form && s.1.is_empty()) {
            return String::new();
        }
        if said.is_empty() {
            said.push((w.form.clone(), String::new()));
        }
        // Readings with the same pronouns share the mention of them.
        let same = said.iter().all(|s| s.1 == said[0].1);
        let of = |form: &str, pronouns: &str| match term {
            Some(term) => w.of.replace("{form}", form).replace("{term}", term) + pronouns,
            None => format!("{form}{pronouns}"),
        };
        if same {
            of(&said.iter().map(|s| s.0.as_str()).collect::<Vec<_>>().join(&w.or), &said[0].1)
        } else {
            said.iter().map(|s| of(&s.0, &s.1)).collect::<Vec<_>>().join(&w.or)
        }
    }

    fn readings(&self, label: &str) -> Vec<Reading> {
        let words: Vec<&str> = label.split_whitespace().collect();
        let mut sets = vec![Tags::new()];
        let mut pronouns = Vec::new();
        let mut i = 0;
        while i < words.len() {
            if words[i] == "object" && i + 1 < words.len() {
                pronouns.push(words[i + 1].to_string());
                i += 2;
                continue;
            }
            // "first/third-person" is "first-person" or "third-person".
            let ending = words[i].rsplit('/').next().and_then(|w| w.find('-').map(|at| &w[at..])).unwrap_or("");
            let whole = |w: &str| if w.contains('-') { w.to_string() } else { format!("{w}{ending}") };
            let options: Tags = words[i].split('/').filter(|w| !w.is_empty()).map(whole).collect();
            if options.len() < 2 || self.together.iter().any(|t| options.is_subset(t)) {
                sets.iter_mut().for_each(|s| s.extend(options.iter().cloned()));
            } else {
                sets = sets.iter().flat_map(|s| options.iter().map(|o| s.iter().chain([o]).cloned().collect())).collect();
            }
            i += 1;
        }
        for r in &self.replace {
            for s in sets.iter_mut().filter(|s| r.tags.is_subset(s)) {
                s.retain(|t| !r.tags.contains(t));
                s.extend(r.with.iter().cloned());
            }
        }
        sets.into_iter().map(|tags| Reading { tags, pronouns: pronouns.clone() }).collect()
    }

    /// Add a reading, joining it with one that differs only in tags that can hold together.
    fn add(&self, readings: &mut Vec<Reading>, new: Reading) {
        for r in readings.iter_mut().filter(|r| r.pronouns == new.pronouns) {
            let differ: Tags = r.tags.symmetric_difference(&new.tags).cloned().collect();
            let joins = |t: &Tags| differ.is_subset(t) && !r.tags.is_disjoint(t) && !new.tags.is_disjoint(t);
            if differ.is_empty() || self.together.iter().any(joins) {
                r.tags.extend(new.tags);
                return;
            }
        }
        readings.push(new);
    }

    fn pronouns(&self, w: &Wording, form: &str, r: &Reading) -> String {
        let mut list = r.pronouns.clone();
        if list.is_empty()
            && let Some(a) = self.attached.iter().find(|a| a.tags.is_subset(&r.tags))
        {
            let form = form.to_lowercase();
            let fits: Vec<&str> = a.text.iter().map(String::as_str).filter(|t| form.ends_with(t)).collect();
            list.push(if fits.is_empty() { a.text.join("/") } else { fits.join("/") });
        }
        if list.is_empty() { String::new() } else { w.attached.replace("{list}", &list.join(&w.and)) }
    }
}

impl Wording {
    fn say(&self, tags: &Tags) -> String {
        let mut left = tags.clone();
        let mut out = Vec::new();
        let mut noun = false;
        for p in &self.phrases {
            if p.tags.is_subset(&left) {
                left.retain(|t| !p.tags.contains(t));
                out.push(p.text.as_str());
                noun |= !p.qualifier;
            }
        }
        if !noun {
            out.push(&self.form);
        }
        out.join(" ")
    }
}

impl Default for FormTable {
    fn default() -> Self {
        Self::from_json(include_str!("forms-default.json")).expect("the built-in table is valid (tested)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ES: &str = include_str!("../../../extensions/lang-es/form-descriptions.json");

    fn say(wording: &str, form: &str, term: &str, labels: &[&str]) -> String {
        let labels: Vec<String> = labels.iter().map(|s| s.to_string()).collect();
        FormTable::from_json(ES).unwrap().describe(wording, form, term, &labels)
    }

    #[test]
    fn spanish_forms_in_english_and_spanish() {
        for (form, term, labels, en, es) in [
            ("hablaron", "hablar", &["third-person plural indicative preterite"][..],
             "third-person plural preterite of hablar", "tercera persona del plural del pretérito de hablar"),
            // Spanish has no one-word present perfect: this label mistranslates "pretérito perfecto simple".
            ("hablaron", "hablar", &["third-person plural present perfect indicative"],
             "third-person plural preterite of hablar", "tercera persona del plural del pretérito de hablar"),
            ("casas", "casa", &["plural"], "plural of casa", "plural de casa"),
            ("bonitas", "bonito", &["plural feminine"], "feminine plural of bonito", "femenino plural de bonito"),
            ("puesto", "poner", &["singular masculine past participle"],
             "masculine singular past participle of poner", "participio masculino singular de poner"),
            ("puesto", "poner", &["participle impersonal"], "past participle of poner", "participio de poner"),
            ("dámelo", "dar", &["second-person singular imperative voseo combined with indirect object me and direct object lo"],
             "second-person singular imperative of dar, with me and lo attached",
             "segunda persona del singular del imperativo de dar, con me y lo"),
            ("comerla", "comer", &["accusative infinitive object-third-person object-singular"],
             "infinitive of comer, with la attached", "infinitivo de comer, con la"),
            ("encargándose", "encargar",
             &["dative/accusative gerund object-third-person object-plural", "dative/accusative gerund object-third-person object-singular"],
             "gerund of encargar, with se attached", "gerundio de encargar, con se"),
            ("urbanizaría", "urbanizar",
             &["first/third-person singular conditional", "first/third-person singular conditional indicative"],
             "first- or third-person singular conditional of urbanizar", "primera o tercera persona del singular del condicional de urbanizar"),
            ("prosperamos", "prosperar", &["first-person plural indicative preterite", "first-person plural present indicative", "first-person plural present/preterite indicative"],
             "first-person plural preterite or first-person plural present of prosperar",
             "primera persona del plural del pretérito o primera persona del plural del presente de prosperar"),
            ("linquee", "linquear",
             &["first/third-person singular present subjunctive/subjunctive", "formal third-person second-person-semantically singular imperative negative"],
             "first- or third-person singular present subjunctive of linquear", "primera o tercera persona del singular del presente de subjuntivo de linquear"),
            ("hablás", "hablar", &["informal second-person singular present indicative vos-form"],
             "second-person singular present (vos) of hablar", "segunda persona del singular del presente (vos) de hablar"),
            ("se", "sé", &["alt-of", "alternative", "misspelling"], "alternative form or misspelling of sé", "forma alternativa o error ortográfico de sé"),
        ] {
            assert_eq!(say("en", form, term, labels), en, "{labels:?}");
            assert_eq!(say("es", form, term, labels), es, "{labels:?}");
        }
    }

    #[test]
    fn labels_that_say_nothing_known_still_name_the_dictionary_form() {
        assert_eq!(say("en", "x", "y", &[]), "form of y");
        assert_eq!(say("en", "x", "y", &["Uruguay"]), "form of y");
        assert_eq!(say("en", "x", "y", &["Uruguay", "plural"]), "plural of y");
        assert_eq!(say("en", "x", "y", &["uncommon form"]), "uncommon form of y");
        assert_eq!(say("tlh", "x", "y", &["plural"]), "plural of y", "an unknown wording is English");
    }

    #[test]
    fn other_languages_get_the_general_table() {
        let t = FormTable::default();
        assert_eq!(t.describe("en", "ging", "gehen", &["first/third-person singular preterite".into()]), "first- or third-person singular preterite of gehen");
        assert_eq!(t.describe("en", "a parlé", "parler", &["third-person singular present perfect".into()]), "third-person singular present perfect of parler");
        assert_eq!(t.wordings(), [("en".to_string(), "English".to_string())]);
        assert!(FormTable::from_json(r#"{"wording":{}}"#).is_err());
    }
}
